# Recorded answers of the Node version

Recorded from ksproxy 0.32.0 (`e4b0a12`) with Node.js 26.15.1, the version that the program files hold. 0.25.1 refuses regex groups with the flag `i` on Node.js 24 and 25, so a recording there would hold those refusals.

`block.jsonl.gz` holds one call whose answer depends on the clock: the rule `regex(get .*.*.*.*.*.*.*.*.*.*.*.*x)` takes about the 100 ms after which it counts as matching, so a fast run records `null`. When `block.js` is unchanged and only that line differs in a new recording, keep the old file (`git checkout -- rust/answers/block.jsonl.gz`).

One file for each module of `src/`: `<module>.jsonl.gz`, a `/` written as `.`. A module is named by the place it had before `src/` was grouped into folders (`log/audit.js` is `audit`, `start/screen/view.js` is `start-screen.view`; `nameOf` in `tools/record.mjs`). Never edit these files. Record them again.

## What a line holds

| Field | What it is |
| --- | --- |
| `m` | the name of the file in `src/`, as above |
| `f` | the function; `default.decide` is a method of the default export of a kind, `default.tool.auditedDetail` one level deeper. The object that holds it is `this` |
| `a` | the arguments |
| `r` or `e` | the value or the error. Compare `e.message` and `e.short` |
| `after` | the arguments as the call left them, only when it changed them. A port changes them the same way |
| `marked` | `true`: the answer comes while the rule tester marks (`marked()` of `allowlist.js`) and has a `trace` |

Every line gave the same answer twice in the replay. `rust/tools/record.mjs` says how a value without a JSON form is written. The files were read with `serde_json` and its default depth limit: every line, deepest 68 levels, longest 533 KB.

`REPORT.json` says for each function how many calls were `kept` and `dropped`, why others were not recorded (`args`, `async`, `result`), and counts `overLimit`, `tooLong`, `sampledOut` and `droppedElsewhere`. Under `half` it holds the calls with half of a surrogate pair.

## Run

```bash
NODE_BIN=/path/to/node-26.15.1/bin rust/tools/record.sh   # the whole suite, about 10 minutes, writes rust/answers/
rust/tools/record.sh -o /tmp/x test/allowlist*.test.js    # a few files, into another folder
node --test rust/tools/tools.test.mjs                     # the tests of the tools
```

Without `NODE_BIN` it takes `/opt/node24/bin`, else the `node` on `PATH`. Only run on Linux, as root: as another user the second replay is weaker. Use a `NODE_BIN` folder with a fixed name, since the recorded environments hold it (here `/var/tmp/node-v26.15.1/node/bin`).

It runs the tests on a copy of the tree in `/var/tmp/ksproxy-record`, gives the values that change from run to run fixed ones (`rename.mjs`), replays each call, and replays the kept ones once more as another user, from another copy of the tree, with an empty `/tmp` and a clock 400 days ahead. A failed test does not stop it: read the printed counts.

## Values that are fixed before the replay

Within one line, different values stay different.

| In the recording | In these files |
| --- | --- |
| Folders of `mkdtemp`: `/tmp/ks-sp-iCVcEB` | `/tmp/ks-sp-tmp001`, `tmp002`, ... |
| Process ids, inode numbers | `10001`, ... |
| Ports that tests pick from 10000 up (proxy, tunnel, `--port`, a fake cluster) | `40001`, ... |
| Other ports from 20000 to 60999 (16443, 16444 and 27017 stay: ksproxy writes them out) | `50001`, ... |
| Times of the run | `2026-01-02T03:04:00.000Z`, `1790000000000`, ...; their order stays |
| `NODE_TEST_WORKER_ID` | `1` |

A value that a test writes out can change too. Such a line is kept only when the replay gives the same answer with the new value.

## Counts

6,474 tests. About 9 fail in the cloud container, with and without the recorder: the IPv6 `doctor` check of `http`, the remote `http` WARN, two reconnects of a `kubernetes` jump host, `masters.openAgain`, the init check of `start`, two `--all-projects` and a memory test of `clientName`.

| | |
| --- | --- |
| Lines kept | 188,872 (12,517 `marked`, 493 with `after`) |
| Calls dropped by the replays | 4,466 |
| Calls with half of a surrogate pair | 18 |
| Functions and methods with a kept answer | 813 of 1084 called |
| Size, packed | 4.9 MB (179 MB unpacked) |

### By part (section 2 of the plan)

The tables from here on are of 0.28.0 and were not counted again; `REPORT.json` is of this recording.

| Part | Exported | With a kept answer | Called, none kept | Not called |
| --- | --- | --- | --- | --- |
| trunk | 274 | 202 (74%) | 32 | 40 |
| ssh | 84 | 52 (62%) | 21 | 11 |
| kube | 69 | 37 (54%) | 22 | 10 |
| http | 75 | 57 (76%) | 7 | 11 |
| sql | 111 | 81 (73%) | 13 | 17 |
| data | 88 | 73 (83%) | 10 | 5 |
| mcpkind | 80 | 49 (61%) | 22 | 9 |
| local | 25 | 20 (80%) | 2 | 3 |
| secrets | 32 | 16 (50%) | 12 | 4 |
| inventory | 63 | 39 (62%) | 12 | 12 |
| wire | 49 | 18 (37%) | 20 | 11 |
| agent | 41 | 20 (49%) | 13 | 8 |
| start | 54 | 16 (30%) | 24 | 14 |
| commands | 42 | 23 (55%) | 15 | 4 |
| screen | 17 | 13 (76%) | 4 | 0 |
| web | 63 | 40 (63%) | 12 | 11 |
| root | 9 | 5 (56%) | 4 | 0 |
| **all** | 1176 | 761 (65%) | 245 | 170 |

### The kinds

`kept/dropped`. Methods are recorded from every caller, also from inside `src/`. The dropped `decide` calls of `local` and `kubernetes` look at files and folders that are gone at replay.

| Kind | `decide` | `validate` | All methods, kept |
| --- | --- | --- | --- |
| command | 6,367/28 | 568/2 | 7,791 |
| elasticsearch | 2,011/0 | 228/0 | 2,985 |
| http | 2,729/0 | 667/0 | 4,591 |
| kafka | 7,242/2 | 171/15 | 7,790 |
| kubernetes | 5,807/108 | 215/25 | 8,149 |
| local | 6,838/1,959 | 303/10 | 7,974 |
| mcp | 134/0 | 575/1 | 1,559 |
| mongodb | 5,014/0 | 146/0 | 5,508 |
| mysql | 9,873/0 | 384/16 | 11,064 |
| postgres | 9,575/0 | 485/22 | 11,192 |
| rabbitmq | 1,093/0 | 214/0 | 1,831 |
| redis | 3,820/0 | 179/0 | 4,638 |
| sqlite | 6,023/7 | 284/0 | 6,698 |
| ssh | 10,838/0 | 427/5 | 13,451 |

## What the limits left out

A function is recorded for at most 3,000 different calls in one test file, and after that only when the answer is a new one (`overLimit`). A line over 512 KiB is not written (`tooLong`). `web/tally.js feedTally` keeps a sample of 300 lines (`sampledOut` 2,705).

| `overLimit` | Calls |
| --- | --- |
| `kinds/engines/sql.js matchSqlWords` | 4,333,740 |
| `allowlist.js matchRule` | 128,992 |
| `kinds/engines/sql-service.js blockedStatement` | 109,668 |
| `kinds/mcp/rules.js allowingRule` | 31,191 |
| `block.js ruleCovers` | 25,584 |
| `kinds/engines/sql.js readStatement` | 24,580 |
| `kinds/ssh/index.js default.decide` | 22,444 |
| `kinds/engines/sql.js splitRule` | 14,014 |
| `kinds/kafka/index.js default.decide` | 6,403 |
| `kinds/local/index.js default.decide` | 2,810 |
| `kinds/command/index.js default.decide` | 1,739 |
| `kinds/mongodb/index.js default.decide` | 1,104 |
| `web/tally.js feedTally` | 1,037 |
| `allowlist.js matchNamed` | 92 |
| `log-format.js idOf` | 1 |

| `tooLong` | Calls |
| --- | --- |
| `kinds/kubernetes/index.js default.scrubText` | 655 |
| `json-place.js repeatedKey` | 5 |
| `kinds/engines/http.js hideSecrets` | 2 |
| `allowlist.js runWays` | 1 |
| `json-place.js jsonErrorPlace` | 1 |
| `kinds/kubernetes/index.js default.decide` | 1 |
| `kinds/shared.js tooDeep` | 1 |
| `kinds/ssh/index.js default.decide` | 1 |
| `session-tools.js readSessionTools` | 1 |
| `trust.js bundleText` | 1 |

## Held only on the recording machine

The second replay dropped 28 lines (`droppedElsewhere`). A port needs its own tests for them.

| Function | Lines |
| --- | --- |
| `token.js revokeToken` | 4 |
| `kinds/command/index.js default.forCheck` | 3 |
| `kinds/command/index.js resolveProgram` | 3 |
| `kinds/command/index.js default.doctor` | 2 |
| `kinds/local/index.js default.scrubDirs` | 2 |
| `tools.js scrubOutput` | 2 |
| `audit.js appendAudit` | 1 |
| `inventory-access.js ownGid` | 1 |
| `inventory-access.js ownUid` | 1 |
| `kinds/command/index.js default.open` | 1 |
| `session.js bornOf` | 1 |
| `session.js commandLine` | 1 |
| `session.js machineMark` | 1 |
| `session.js readSession` | 1 |
| `ssh-askpass.js startedAsProgram` | 1 |
| `token.js checkToken` | 1 |
| `token.js noteUse` | 1 |
| `token.js tokenLines` | 1 |

## What still differs between two recordings

Compared with `diff -r` after two whole runs of 0.26.0. All other files were the same byte for byte. After `f84fb88` only the files of `sql`, `mongodb`, `postgres`, `mysql`, `redis`, `http`, `inventory` and `paths` took the new bytes. A file whose only changes from one recording to the next are of these kinds keeps its old bytes.

| File | Lines that differ | Why |
| --- | --- | --- |
| `vault.jsonl.gz` | most (about 100) | random keys, nonces and sealed bytes; how often `itemFile` runs |
| `kinds.kubernetes.index.jsonl.gz` | 38 of 8,147 | random UUIDs and cut folder names in `scrubText`; a URL with a random port inside base64 |
| `kinds.redis.index.jsonl.gz` | 5 of 4,641 | a URL with a random port inside base64 |
| `kinds.mcp.index.jsonl.gz` | 4 of 1,565 | random secret values |
| `kinds.mcp.browser-login.jsonl.gz` | 3 of 6 | random PKCE verifier |
| `trust.jsonl.gz` | 3 of 19 | the test makes new certificates |
| `kinds.shared.jsonl.gz` | 2 of 53 | random secret values |
| `kinds.ssh.index.jsonl.gz` | 2 of 13,451 | a URL with a random port inside base64 |
| `block.jsonl.gz` | 1 of 3,110 | a slow `regex(...)` block rule: `blockRefusal` gives `null` or the refusal, as the time limit allows. **This line depends on the speed of the machine** |
| `token.jsonl.gz` | 1 of 14 | a random token hash |
| `REPORT.json` | a few counts | the counts of `vault.js itemFile` and `block.js blockRefusal` |

## What needs tests by hand

| What | Where in `src/` |
| --- | --- |
| `decide` of `local` with a real folder | `kinds/local/` |
| SQL | `kinds/engines/sql.js` 83 |
| Naming time limit and its check | `allowlist.js` 1484, 1524 |
| File roots | `kinds/engines/file-roots.js` 157-179 |
| Kubernetes | `kinds/kubernetes/cluster.js` 816, 825 |
| Links that do not resolve | `kinds/local/folder.js` 221-228, `kinds/sqlite/index.js` 165 |
| Tunnels | `kinds/engines/tunnel.js` 502-685 |
| MCP | `kinds/engines/mcp-client.js` 341-377, `kinds/mcp/index.js` 848-855 |

### Functions that lost more calls than they kept

`kept/dropped`. A port of these is checked less than the counts suggest.

`audit.js readAuditEntries` 1/120, `audit.js rotateAudit` 1/2, `audit.js rotatedLogs` 3/12, `exec.js programsBelow` 2/5, `inventory-access.js checkAccess` 1/2, `inventory.js credentialVariables` 2/27, `inventory.js loadInventory` 2/104, `inventory.js referencesOf` 1/3, `inventory.js routeKeyFiles` 1/24, `inventory.js tunnelRoute` 2/200, `kinds/command/index.js default.doctor` 2/3, `kinds/command/index.js default.forCheck` 2/6, `kinds/command/index.js resolveProgram` 6/16, `kinds/engines/command.js workRoot` 1/2, `kinds/engines/file-roots.js fileRootsRefusal` 47/116, `kinds/kafka/index.js default.forCheck` 3/8, `kinds/kafka/index.js default.open` 10/12, `kinds/local/folder.js reviewProblem` 2/52, `kinds/local/index.js default.doctor` 2/4, `listen-status.js listenerLines` 1/6, `mcp.js inventoryForTools` 1/2, `mcp.js listedTools` 3/6, `paths.js expandHome` 1/2, `paths.js stateDir` 16/19, `portforward.js forwardCluster` 1/12, `portforward.js forwardOfTarget` 1/132, `portforward.js forwardWarnings` 1/2, `portforward.js forwardsOf` 1/26, `portforward.js newClusters` 1/5, `projects.js everySecretFile` 1/55, `projects.js liveSessions` 1/3, `projects.js otherInventories` 2/58, `projects.js projectNames` 1/8, `projects.js usedPorts` 2/11, `rules-history.js historyRecords` 1/5, `rules-history.js latestRules` 1/3, `rules-history.js ruleTextAt` 6/14, `secret-file.js leftSecretFiles` 1/4, `session.js commandLine` 1/11, `session.js processStartTime` 1/3, `start.js routesOf` 1/2, `trust.js readExtraCas` 1/16, `vault.js listItems` 6/30, `vault.js readItem` 15/26, `vault.js seal` 6/20, `web/data.js readProjects` 1/127, `web/data.js writtenOf` 2/24, `web/project-lines.js secretsLineOf` 2/3, `web/read.js sessionForwards` 1/4

### Functions without a kept answer

Only layer 2 of the plan (section 4: tests written anew) covers these, and calls from one module of `src/` to another, but for the methods of the kinds. Letters: `a` async, `g` an argument has no JSON form, `r` the result has none, `d` every call gave another answer in a replay, `h` half of a surrogate pair. No letter: no test calls it (for a function: from outside `src/`), or it is exported again with `export { }` and not wrapped.

### trunk

- `allowlist.js`: `decideNamed` (g), `fieldWarnings` (g), `marked` (g), `markedWith` (g), `namingReadings` (d), `readerTrace` (g), `withCaseGroups` (g)
- `audit.js`: `appendAudit` (d), `moveToRotated` (g), `plainAscii`, `ruleShown`, `sanitizeForTerminal`, `upText`
- `block.js`: `negativeLook`
- `checks.js`: `absolutePath`, `checkCommon`, `checkHost`, `checkPort`, `checkServiceUrl`, `headerPlace`, `isObject`, `isSecretName`, `portUsed`, `sessionVariable`
- `exec.js`: `endPrograms` (d), `run` (ga)
- `kinds/command/block-words.js`: `neverBlocksText`, `ruleWords`
- `kinds/engines/command.js`: `runClient` (ga)
- `kinds/engines/connection-string.js`: `gssRequired`, `isCaFileOption`, `requireAuth`
- `kinds/engines/doctor.js`: `clientVerdict`, `httpVerdict` (g), `reasonOf`, `respVerdict`, `stopped`
- `kinds/engines/http.js`: `authSecrets`, `decideRequest`, `endingProblem`, `notNamed`, `send` (ga), `trimmedForms`, `tunnelConnect` (g)
- `kinds/engines/resp.js`: `exchange` (g), `streamConnector` (g)
- `kinds/engines/string-target.js`: `checkUriEnv`, `hiddenEntries`, `withTarget`
- `kinds/local/folder.js`: `pathsProblem`, `writtenProblem`, `writtenValues`
- `opening-line.js`: `noticeOf`, `openingNotice` (g)
- `paths.js`: `dropDataVolume`
- `self.js`: `ownFile` (g)
- `server-change.js`: `serverAddressOf` (g)
- `session.js`: `bornOf` (gd), `holdsSocket`, `isProxyCommand`, `machineMark` (gd), `pidGone` (g)
- `spans.js`: `spansOf` (g)
- `started.js`: `endLeftovers` (a), `noted` (r), `openList` (g)
- `text.js`: `sanitizeForTerminal`
- `trust.js`: `applyExtraCas` (g), `hasExpired` (g), `readCaText` (gd), `readLimitedFile` (g), `trustLines` (g)

### ssh

- `kinds/engines/tunnel.js`: `checkTo`, `join`, `openListener` (g), `openStream` (r), `sharedMasters` (gr)
- `kinds/ssh/askpass.js`: `afterItGotText`, `askpassServer` (a), `endText`, `refusedText`, `terminalQuestion` (gr)
- `kinds/ssh/connection-words.js`: `connectionMask` (r)
- `kinds/ssh/index.js`: `checkPasswordEnv`, `default.close` (a), `default.doctor` (ga), `default.open` (ga), `default.reapStale` (a), `default.state` (a), `sshConnection`
- `kinds/ssh/init.js`: `checkInitList`, `checkInitRuns` (ga)
- `kinds/ssh/login-texts.js`: `afterItGotText`, `endText`
- `kinds/ssh/master.js`: `checkMaster` (a), `closeMaster` (a), `closeStaleSockets` (a), `openMaster` (ga), `stopMaster` (g)
- `kinds/ssh/password-login.js`: `keyAloneText`, `lookedUpLogin` (g), `savedPasswordLogin` (g)
- `ssh-askpass.js`: `askOnce` (a), `main` (g)

### kube

- `kinds/engines/pod-stream.js`: `apiGet` (ga), `clientFrame` (d), `findPod` (a), `frameReader` (r), `podStream` (gr)
- `kinds/kubernetes/cluster.js`: `argsRefusal`, `blockRuleWarnings`, `closeCluster` (ga), `killProxy`, `kubeReach`, `lockWarnings`, `openCluster` (a), `portHeld` (a), `portListening` (ga), `probeVersion` (a), `reapStaleProxies` (ga), `tunnelPortInUse`, `versionCheck`
- `kinds/kubernetes/forward.js`: `closeForwardProxy` (ga), `forwardHealth` (g), `openForwardProxy` (ga)
- `kinds/kubernetes/index.js`: `checkKubeconfigPath`, `default.close` (g), `default.doctor` (ga), `default.onCloseTimeout` (g), `default.open` (ga), `default.reapStale` (a), `default.state` (ga), `kubeConnection`
- `kinds/kubernetes/routes.js`: `clusterForwards` (g), `routeAsks`, `routeMasters` (gr)

### http

- `kinds/elasticsearch/index.js`: `default.doctor` (g), `default.perform` (g), `fixedRefusal`
- `kinds/engines/http-block.js`: `blockField`, `blockLines`, `checkHttpBlock`
- `kinds/engines/http-service.js`: `httpServiceKind`, `plainSegment`
- `kinds/http/index.js`: `OVERRIDE_ENDINGS`, `default.doctor` (ga), `default.perform` (g), `endingsNote`
- `kinds/http/reach.js`: `hostAnswers` (g)
- `kinds/rabbitmq/index.js`: `default.doctor` (g), `default.downMessage`, `default.perform` (g), `default.valueProblem`, `fixedRefusal`

### sql

- `kinds/engines/sql-connection.js`: `namedAddress`, `withConnection` (g)
- `kinds/engines/sql-service.js`: `blockedLine`, `checkReadOnly`, `checkSqlAllow`, `decideStatement`, `sqlServiceKind`, `statementFieldWarnings`
- `kinds/engines/sql.js`: `calledFunctions`, `sqlBlockRuleWarnings`, `sqliteNameAt`, `valueLength`, `widePattern`, `withFirst`
- `kinds/mysql/index.js`: `clientFamily` (g), `default.doctor` (g), `default.downMessage`, `default.open` (ga), `default.perform` (ga), `default.valueProblem`
- `kinds/postgres/index.js`: `default.doctor` (g), `default.open` (ga), `default.perform` (g)
- `kinds/sqlite/index.js`: `checkFile`, `default.doctor` (g), `default.open` (g), `default.perform` (ga), `default.probe` (a), `dotCommandLine`, `versionProblem` (g)

### data

- `kinds/command/index.js`: `checkProgram`, `default.perform` (ga), `default.reapStale` (a), `refusedName`, `withArgv`
- `kinds/kafka/index.js`: `default.doctor` (g), `default.perform` (g)
- `kinds/mongodb/index.js`: `default.doctor` (g), `default.open` (ga), `default.perform` (g)
- `kinds/redis/connection.js`: `redisConnection` (g), `withUri`
- `kinds/redis/index.js`: `default.doctor` (g), `default.perform` (g)
- `kinds/redis/words.js`: `regexRuleNeeds`

### mcpkind

- `kinds/engines/mcp-client.js`: `cleanLine`, `connectHttp` (ga), `connectStdio` (ga), `endText`, `shownText`
- `kinds/mcp/activity.js`: `activityOf`
- `kinds/mcp/answer.js`: `endText`
- `kinds/mcp/browser-login.js`: `browserLogin` (g), `listenForAnswer` (a), `newState` (d), `pkcePair` (d), `readTokens` (g)
- `kinds/mcp/discover.js`: `discover` (ga)
- `kinds/mcp/export.js`: `fitTools`, `isDuplicate` (g), `toolsFileText` (g)
- `kinds/mcp/index.js`: `default.close` (g), `default.doctor` (g), `default.downMessage` (g), `default.hiddenNow` (g), `default.open` (ga), `default.perform` (g), `default.probe` (g), `default.refusedReason` (g)
- `kinds/mcp/login.js`: `openLogin` (g), `withLoginLock` (g)
- `kinds/mcp/oauth-client.js`: `clientIdFor` (g)
- `kinds/mcp/oauth-http.js`: `askJson` (ga)
- `kinds/mcp/rules.js`: `blockOf`, `ruleArguments`, `ruleTool`

### local

- `kinds/local/index.js`: `default.open` (gd), `default.state` (a)
- `kinds/local/scope.js`: `listedPathsProblem`, `optionProblem`, `programsProblem`

### secrets

- `credentials.js`: `credentialRefs` (r), `isPlainUser`
- `keychain.js`: `keychainLoad` (ga), `keychainSave` (ga)
- `secret-command.js`: `runSecretCommand` (ga)
- `secret-file.js`: `checkKubeconfig` (a), `fetchPrivate` (g), `limitsChecker`, `secretFiles` (r)
- `secret-sources.js`: `secretSources` (g)
- `terminal.js`: `makeTerminal` (g), `readHidden` (g)
- `vault-access.js`: `vaultAccess` (gr)
- `vault.js`: `isBase64`, `readFileOfStore`, `writeItem` (g)

### inventory

- `doctor-folder.js`: `makeDoctorFolder`, `reapDoctorFolders` (a)
- `inventory-access.js`: `checkNamed` (g), `inspectFiles` (g), `isPrivateGroup` (g), `unwritableText` (g)
- `inventory.js`: `oldFieldWarnings` (d), `routeKnownHosts`
- `portforward.js`: `checkForwardAddress`, `checkSection`, `checkSharedRoute`, `heldByTargets`, `keepForwards`, `settleForwards`, `sharedNames`, `takeForward`, `validateForwarded`
- `projects.js`: `everyCredential` (d), `otherSecretFiles` (d), `portProblem` (g), `projectFileNames` (d), `projectFolders`, `readableInventories` (d)
- `select.js`: `checkbox` (g)

### wire

- `broker.js`: `answerBytes`, `askCall` (ga), `callSocketOpen` (a), `sendAndClose` (g), `startCallServer` (g)
- `control.js`: `askControl` (g), `startControlServer` (g)
- `listen.js`: `clientBook` (g), `liveListener`, `startListener` (g)
- `log-follow.js`: `eachLine` (g), `startFollower` (g)
- `log-format.js`: `fitName`, `makeLogPrinter` (gr), `render`
- `log-read.js`: `isCall`, `lastCallSummary`, `lineSubjects`, `logRows`, `selectionOf`, `sessionEntries`
- `review.js`: `askModel` (g), `askReview` (ga), `startReviewServer` (ga)
- `token.js`: `checkToken` (gd), `digestOf`, `newToken` (gd), `noteUse` (gd), `revokeToken` (gd), `tokenLines` (gd), `tokenState` (gd)

### agent

- `all-projects.js`: `allProjects` (r)
- `mcp-all.js`: `serveAll` (g)
- `mcp.js`: `answerOnStdio`, `failure`, `handleMessage` (ga), `listWatch` (g), `loopPass`, `oneProject` (r), `serve` (g), `stdioCall`, `stopSwitch`
- `session-tools.js`: `fileStamp`, `readSessionTools` (h), `sessionStamp`, `toolsStamp` (d)
- `tools.js`: `answerCall` (g), `callTool` (ga), `holdTunnel` (gr), `keepTunnel` (g), `listedTargets`, `targetState` (a)

### start

- `reconnect-cli.js`: `reconnectCommand` (g)
- `start-live.js`: `makeRows` (g)
- `start-many.js`: `listenerProblem`, `loadProject`, `notRunning`, `parseAddresses`, `readTls`, `runningSession`, `servedEnvs` (d), `startMany` (g), `tokenProblem`, `wrapProcess` (g)
- `start-table.js`: `makeStartTable` (r), `shownDescription`
- `start.js`: `bounded` (g), `checkRouteSockets` (g), `chooseTargets` (ga), `closeTarget` (g), `clustersOf` (d), `goneTextOf` (g), `healthEvery`, `loginMemory` (r), `namesByKind`, `openAskpass` (a), `openFirstServers` (g), `openTarget` (g), `openTunnel` (g), `openWebPage` (g), `prepareTargets`, `readSecrets` (ga), `sshTooOld` (a), `start` (g), `stopSignals` (r), `storeOfReconnect` (g), `trustCas`, `tunnelChecked` (g), `upFields`, `wayOutOf`

### commands

- `cli.js`: `main` (g), `runCli` (g)
- `doctor.js`: `doctor`
- `owner-ports.js`: `listenOwner` (g), `ownerForwards` (d), `ownerPorts` (g), `portAnswers` (a), `portBusy` (a), `routeGone`, `withoutLocalPort`
- `portforward-cli.js`: `portforwardCommand` (g)
- `rule-tester.js`: `answerTest` (g), `exactInput` (g), `inputTyped` (g), `makeTestRouter` (g)
- `rules-history.js`: `recordRules` (gd), `ruleLookup` (r)
- `secrets-cli.js`: `secretsCommand` (g)
- `validate.js`: `validate`

### screen

- `start-screen/index.js`: `makeScreen` (g)
- `start-screen/state.js`: `makeState` (r)
- `start-screen/term.js`: `makeTerm` (g)
- `start-screen/view.js`: `screenLines` (g)

### web

- `web/data.js`: `sessionView` (a)
- `web/lines.js`: `unlogLine`
- `web/page-process.js`: `assetFiles` (g), `runPage` (g)
- `web/process.js`: `lineSplitter` (g), `openPage` (ga)
- `web/project-lines.js`: `errorText`, `forwardLines`, `keyOf`, `labelOf`, `outName`, `projectLineOf`, `settingsOf`, `targetLines`
- `web/read.js`: `entryAt` (d), `firstRead` (g), `logFiles`, `olderLines`, `tokenDates` (d)
- `web/server.js`: `startPage` (g)
- `web/state.js`: `makeState` (gr)
- `web/tester-route.js`: `makeTestAsker` (g), `messageOf` (g)

### root

- `entry.js`: `runEntry` (g)
- `kinds/index.js`: `cliName` (g), `countOf` (g), `flaggedKinds` (r)
