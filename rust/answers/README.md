# Recorded answers of the Node version

One file for each module of `src/`: `<module>.jsonl.gz`, a `/` written as `.`. Each line is one call of an exported function: `m` the file, `f` the function (`default.decide`: a method of the default export of a kind, called with the object that holds it as `this`; `default.tool.auditedDetail` is one level deeper), `a` the arguments, `r` the value or `e` the error. Every line gave the same answer again in a fresh process. `REPORT.json` says for each function how many calls were kept and dropped, why others were not recorded (`args`, `async`, `result`), and holds under `half` the calls with half of a surrogate pair. `rust/tools/record.mjs` says how a value without a JSON form is written.

Never edit these files. Record them again.

**The files here are older than the tools.** They were recorded with the tools of `e22754f` and will be recorded again. Until then:

- 2,573 lines change an argument and do not say so (`web/tally.js feedTally` 2,323, `validate` of `kubernetes` 199, `mongodb/document.js boundCommand` 35, `allowlist.js runWays` 9).
- About 25 lines hold only on the machine of the recording (user and group id, process start times, files and folders of that machine).
- No line has `marked` or `after`, and `REPORT.json` counts no left out calls.

## What a line holds

Beside `m`, `f`, `a` and `r` or `e`:

- `"marked": true`: the answer comes while the rule tester marks (`marked()` of `allowlist.js`), and has a `trace`.
- `after`: the arguments as the call left them, only when it changed them. A port changes its own arguments the same way.
- Of an error, compare `e.message` and `e.short`.

`REPORT.json` can also count, for a function: `overLimit` and `tooLong` (calls not written: past 3,000 of one function in one test file with an answer seen before, or a line over 512 KiB), `sampledOut` (`feedTally` keeps 300 lines) and `droppedElsewhere` (held only where it was recorded).

## Run

```bash
rust/tools/record.sh              # the whole suite, about 6 minutes, writes rust/answers/
rust/tools/record.sh -o /tmp/x test/allowlist*.test.js   # a few files, into another folder
```

It copies the tree to `/var/tmp/ksproxy-record/tree` (made new each time), runs the tests there with the recorder, fixes the values that change from run to run (`rust/tools/rename.mjs`), replays each call, and replays the kept ones once more as another user, from another copy of the tree, with an empty `/tmp` and a clock 400 days ahead. As root it runs all of this as the user `tester`. It needs Node.js 24 (`/opt/node24/bin` or the `node` on `PATH`; `NODE_BIN` names another folder). Only run on Linux.

A test that fails does not stop it: read the printed counts. The log stays in `/var/tmp/ksproxy-record/test.log`.

## Values that are fixed before the replay

Within one line, different values stay different.

| In the recording | In these files |
| --- | --- |
| Folders of `mkdtemp`: `/tmp/ks-sp-iCVcEB`, `cmd-lWfdQr` | `/tmp/ks-sp-tmp001`, `tmp002`, ... |
| The copy of the tree, the home folder of the run | always `/var/tmp/ksproxy-record/...` |
| Process ids | `10001`, ... |
| Ports of proxies and tunnels, and others that tests pick from 10000 up (seen ports, a fake cluster's ports, `--port`) | `40001`, ... |
| Other ports from 20000 to 60999 (16443, 16444 and 27017 stay: ksproxy writes them out) | `50001`, ... |
| Inode numbers | `10001`, ... |
| Times of the run (ISO, milliseconds, log file names, and the date and time of a log row) | `2026-01-02T03:04:00.000Z`, `1790000000000`, ...; their order stays |
| `NODE_TEST_WORKER_ID` | `1` |

Some of these also change a value that a test writes out, such as a port above 20000. Such a line is kept only when the replay gives the same answer with the new value.

## Counts

Recorded from `src/` as in 0.25.0 (`b8d516c`), 5,936 tests.

| | |
| --- | --- |
| Calls kept | 155,382 |
| Calls dropped by the replay | 15,410 |
| Calls with half of a surrogate pair | 18 |
| Functions and methods with a kept answer | 764 of 998 called |
| Size, packed | 5.7 MB (139 MB unpacked) |

The tests that fail in the cloud container fail with and without the recorder (8 in each of the last two runs): the IPv6 `doctor` check of `http`, the remote `http` WARN, two reconnects of a `kubernetes` jump host, `masters.openAgain`, the init check of `start`, two `--all-projects`.

## The kinds

The methods of each kind are recorded from every caller, also from inside `src/`. `kept/dropped`:

| Kind | `decide` | `validate` | All methods, kept |
| --- | --- | --- | --- |
| command | 4,850/1,531 | 567/2 | 6,279 |
| elasticsearch | 1,762/228 | 333/0 | 2,944 |
| http | 2,009/718 | 766/0 | 4,055 |
| kafka | 6,644/15 | 171/15 | 7,192 |
| kubernetes | 4,932/979 | 216/25 | 7,218 |
| local | 5,645/2,857 | 303/10 | 6,777 |
| mcp | 36/98 | 575/1 | 1,460 |
| mongodb | 4,743/35 | 145/0 | 5,234 |
| mysql | 8,322/1,491 | 384/16 | 9,513 |
| postgres | 7,396/1,924 | 485/22 | 9,013 |
| rabbitmq | 980/113 | 317/0 | 1,924 |
| redis | 3,687/132 | 177/0 | 4,501 |
| sqlite | 4,663/1,367 | 284/0 | 5,338 |
| ssh | 7,452/1,741 | 425/5 | 10,051 |

Why calls of a method are dropped:

- The rule tester was marking: a module-wide switch in `allowlist.js` adds `trace` to a decision. In the files here these calls are missing, and not every one has a twin without marking: 129 had none. The tools now keep them with `"marked": true`.
- `local`, `command` and `kubernetes` look at files and folders (the paths of a rule, ksproxy's own files, `--from-file`), and those are gone at replay.
- A `regex(...)` rule that ran out of its time limit in the test may be in time in the replay.

All 98 dropped `decide` calls of `mcp` are of the first kind.

## What still differs between two recordings

Compared with `diff -r` after two whole runs. All other files were the same byte for byte.

| File | Lines that differ | Why |
| --- | --- | --- |
| `vault.jsonl.gz` | 98 of 123 | random keys, nonces and sealed bytes |
| `token.jsonl.gz` | 3 of 21 | random tokens and their hashes |
| `trust.jsonl.gz` | 3 of 18 | the test makes new certificates |
| `kinds.mcp.browser-login.jsonl.gz` | 3 of 6 | random PKCE verifier |
| `kinds.shared.jsonl.gz` | 2 of 48 | random secret values |
| `kinds.mcp.index.jsonl.gz` | 3 of 1,466 | random secret values; a URL with a random port inside base64 |
| `kinds.redis.index.jsonl.gz` | 2 of 4,508 | a URL with a random port inside base64 |
| `kinds.ssh.index.jsonl.gz` | 3 of 10,051 | the same, and one `validate` call more or less (timing) |
| `kinds.kubernetes.index.jsonl.gz` | 39 of 7,218 | random UUIDs in `scrubText`; two lines with a port written `--port=N`; one `validate` call more or less |
| `REPORT.json` | a few counts | how often `audit.js readAuditEntries`, `vault.js itemFile` and `validate` of `kubernetes` and `ssh` run depends on timing |

## Functions that lost more calls than they kept

`kept/dropped`. A Rust port of these is checked less than the counts suggest.

`audit.js appendAudit` 1/129, `audit.js readAuditEntries` 1/120, `audit.js rotateAudit` 1/2, `audit.js rotatedLogs` 3/12, `exec.js programsBelow` 2/5, `inventory-access.js checkAccess` 1/2, `inventory.js credentialVariables` 2/27, `inventory.js loadInventory` 2/104, `inventory.js referencesOf` 1/3, `inventory.js routeKeyFiles` 1/24, `inventory.js tunnelRoute` 2/200, `kinds/command/index.js resolveProgram` 9/13, `kinds/engines/command.js workRoot` 1/2, `kinds/engines/file-roots.js fileRootsRefusal` 47/116, `kinds/kafka/index.js default.forCheck` 3/8, `kinds/kafka/index.js default.open` 10/12, `kinds/kubernetes/index.js default.freeSample` 1/4, `kinds/local/folder.js reviewProblem` 2/52, `kinds/local/index.js default.doctor` 2/4, `kinds/mcp/index.js default.decide` 36/98, `listen-status.js listenerLines` 1/6, `mcp.js inventoryForTools` 1/2, `mcp.js listedTools` 3/6, `paths.js expandHome` 1/2, `paths.js stateDir` 16/19, `portforward.js forwardCluster` 1/12, `portforward.js forwardOfTarget` 1/132, `portforward.js forwardWarnings` 1/2, `portforward.js forwardsOf` 1/26, `portforward.js newClusters` 1/5, `projects.js everySecretFile` 1/55, `projects.js liveSessions` 1/3, `projects.js otherInventories` 2/58, `projects.js projectNames` 1/8, `projects.js usedPorts` 2/11, `rules-history.js historyRecords` 1/5, `rules-history.js latestRules` 1/3, `rules-history.js ruleTextAt` 6/14, `secret-file.js leftSecretFiles` 1/4, `session.js commandLine` 1/9, `start.js routesOf` 1/2, `token.js checkToken` 1/2, `trust.js readExtraCas` 1/16, `vault.js listItems` 6/30, `vault.js readItem` 15/26, `vault.js seal` 6/20, `web/data.js readProjects` 1/126, `web/data.js writtenOf` 2/24, `web/page-process.js pageFiles` 1/2, `web/project-lines.js secretsLineOf` 2/3, `web/read.js sessionForwards` 1/4

## What is not covered here

Only layer 2 of the plan (section 4: tests written anew) covers these.

- The functions and methods below. Letters: `a` async, `g` an argument has no JSON form, `r` the result has none, `d` every call gave another answer in the replay, `h` half of a surrogate pair. No letter: no test calls it (for a function: from outside `src/`), or it is exported again with `export { }` and not wrapped.
- Calls from one module of `src/` to another, but for the methods of the kinds.
- More than 3,000 different calls of one function in one test file, unless the answer is a new one.

## What needs tests by hand

| Where in `src/` | Lines |
| --- | --- |
| `decide` of `local` with a real folder | |
| `kinds/engines/sql.js` | 83 |
| `allowlist.js` | 1451, 1491 |
| `kinds/engines/file-roots.js` | 157-179 |
| `kinds/kubernetes/cluster.js` | 813, 822 |
| `kinds/local/folder.js` | 221-228 |
| `kinds/sqlite/index.js` | 165 |
| `kinds/engines/tunnel.js` | 499-682 |
| `kinds/engines/mcp-client.js` | 340-376 |
| `kinds/mcp/index.js` | 848-855 |

| Part | Exported | With a kept answer | Called, none kept | Not called |
| --- | --- | --- | --- | --- |
| trunk | 263 | 202 (77%) | 25 | 36 |
| ssh | 84 | 52 (62%) | 21 | 11 |
| kube | 69 | 37 (54%) | 22 | 10 |
| http | 75 | 57 (76%) | 7 | 11 |
| sql | 111 | 81 (73%) | 13 | 17 |
| data | 88 | 73 (83%) | 10 | 5 |
| mcpkind | 80 | 49 (61%) | 22 | 9 |
| local | 25 | 20 (80%) | 2 | 3 |
| secrets | 32 | 16 (50%) | 12 | 4 |
| inventory | 63 | 39 (62%) | 12 | 12 |
| wire | 49 | 22 (45%) | 16 | 11 |
| agent | 38 | 20 (53%) | 12 | 6 |
| start | 54 | 16 (30%) | 24 | 14 |
| commands | 42 | 23 (55%) | 15 | 4 |
| screen | 17 | 13 (76%) | 4 | 0 |
| web | 63 | 39 (62%) | 13 | 11 |
| root | 9 | 5 (56%) | 4 | 0 |
| **all** | 1162 | 764 (66%) | 234 | 164 |

### trunk

- `allowlist.js`: `decideNamed` (g), `fieldWarnings` (g), `marked` (g), `markedWith` (g), `namingReadings` (d), `readerTrace` (g)
- `audit.js`: `moveToRotated` (g), `plainAscii`, `ruleShown`, `upText`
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
- `session.js`: `pidGone` (g)
- `spans.js`: `spansOf` (g)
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
- `token.js`: `digestOf`, `newToken` (gd), `tokenState` (gd)

### agent

- `all-projects.js`: `allProjects` (r)
- `mcp-all.js`: `serveAll` (g)
- `mcp.js`: `answerOnStdio`, `failure`, `handleMessage` (ga), `listWatch` (g), `oneProject` (r), `serve` (g)
- `session-tools.js`: `fileStamp`, `readSessionTools`, `sessionStamp`, `toolsStamp` (d)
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
- `web/page-process.js`: `assetFiles` (g), `ownPageFiles` (g), `runPage` (g)
- `web/process.js`: `lineSplitter` (g), `openPage` (ga)
- `web/project-lines.js`: `errorText`, `forwardLines`, `keyOf`, `labelOf`, `outName`, `projectLineOf`, `settingsOf`, `targetLines`
- `web/read.js`: `entryAt` (d), `firstRead` (g), `logFiles`, `olderLines`, `tokenDates` (d)
- `web/server.js`: `startPage` (g)
- `web/state.js`: `makeState` (gr)
- `web/tester-route.js`: `makeTestAsker` (g), `messageOf` (g)

### root

- `entry.js`: `runEntry` (g)
- `kinds/index.js`: `cliName` (g), `countOf` (g), `flaggedKinds` (r)
