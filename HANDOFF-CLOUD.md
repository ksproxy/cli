# Handoff: ksproxy after 0.25.0

**State of 2026-12-26, 06:45 UTC, read this first.** 0.32.0 is released (0.30.0 to 0.32.0: the interactive screen of `start`, earlier runs, logos and an icon font, `mcp-template` for more agent programs), and the branch `rust` holds all of 0.32.0, green on Linux beside Node 26.15.1: the first section of `plans/10-rust-state.md` says what is left. The rest of this paragraph is older. On 2026-12-24: 0.29.0 is released (own kinds, the ping of a command target, cassandra, mssql, oracle: plans 13 and 14 are done). The branch `rust` holds all of 0.29.0 and is green on Linux; what is left of plan 10 is in the first section of `plans/10-rust-state.md`. The rest of this paragraph is older. Releases up to 0.28.0 are out. The Rust move (plan 10) was paused and goes on again since 2026-12-24 (the owner: "continue rust"), at the end of its step 4: `plans/10-rust-state.md` says where it stands. In work now, in the Node version, by his word: a kind that the user defines himself (`plans/14-own-kinds.md`) and the kinds `cassandra`, `mssql`, `oracle` (`plans/13-cassandra-mssql-oracle.md`). Plans 11 and 12 are released (0.26.0 to 0.28.0). The sections below are of 0.25.0; where they differ from this note, the note and the newer plan files hold.

Written 2026-12-22 for an agent in a Claude cloud session. It replaces the earlier versions. It stands on the branch `handoff` of `ksproxy/cli`, with the plans beside it. Everything you need is here and in the repository.

**Leave these files on their branch.** Do not merge that branch, change it, or copy its files to another one. The repository is public.

## 1. Your task

Items 1 to 3, 8 and 9 are done and released. Item 10 (ksproxy in Rust) is in work since 2026-12-22: only its step 0 has the owner's yes. Items 6 and 7 wait for it and are not started. Read the plan of an item when you begin it, not before.

**Items 4 and 5 are dropped** (the owner, 2026-12-22: "Use the client programs"; building the clients anew "would be more risk"). `mysql`, `mariadb` and `psql` stay the way to those databases, and item 6 uses client programs too. Do not go on with `builtin-mysql2` or `builtin-clients`, and do not merge them.

**Start an item only when the owner says to start that item** (2026-12-22: "I have not said to start"). A rule on how to run the work, such as nested sessions in parallel, is no such word.

| # | Item | Plan | Branch | Goes out as | State |
| --- | --- | --- | --- | --- | --- |
| 1 | More logins and headers for `http`, `mcp` and `command` | `plans/1-wide-support.md` | `wide-support` | normal release | released, 0.18.0 |
| 2 | Saved ssh passwords | `plans/2-ssh-passwords.md` | `ssh-passwords` | normal release | released, 0.18.0 |
| 3 | The web page, `ksproxy start --view` | `plans/3-web-page.md`, `web-page-design/` | `web-page` | normal release | released, 0.18.0 to 0.20.1 |
| 4 | Built-in MySQL client, on the package `mysql2` | `plans/4-mysql-client.md` | `builtin-mysql2`, not merged | - | **dropped** 2026-12-22 |
| 5 | PostgreSQL without `psql`, on the package `pg` | `plans/5-postgres-client.md` | none | - | **dropped** 2026-12-22 |
| 6 | New kinds: ClickHouse, Trino, Cassandra, SQL Server, Oracle | `plans/6-new-kinds.md` | `new-kinds` | alpha | waits for the owner's word; with client programs |
| 7 | Windows without WSL | `plans/7-windows.md` | `windows` | beta | waits for the owner's word |
| 8 | One `credentials` form for every kind, files as secrets, `ksproxy validate` | `plans/8-credentials.md` | `credentials` | normal release | released, 0.24.0 |
| 9 | Install without Node.js: one program file per platform, `install.sh` | `plans/9-install.md` | `binaries`, in `main` | normal release | released, 0.25.0 |
| 10 | ksproxy in Rust, built by many nested sessions at once | `plans/10-rust.md` | `rust`, `rust-*` | alpha, then a normal release | **step 0 in work** (safety net and trials) since 2026-12-22; ends at gate 0, where the owner decides go or stop |

**First check three things.** If one is wrong, stop and tell the owner:

1. `git fetch origin && git show origin/main:package.json` says version `0.25.0`, or a later one that the owner told you about.
2. `docker info` works. Item 6 needs real database servers. On 2026-12-18 the account had only the environment `Default`, which has no Docker. Propose to the owner that the real-server checks run in the `e2e` workflow on GitHub (section 4, "Tests"), as the trial on `builtin-clients` did.
3. You can start nested cloud sessions and subagents and choose their model (section 4, "Models").

**Also look for work that exists already:** `git branch -r`. `builtin-clients` and `builtin-mysql2` hold work for item 4, which is dropped.

### How one item goes

1. Start from `origin/main`, or go on with the branch named above.
2. Ask the questions that its plan lists under "Ask the owner first", all in one message, with your proposal for each. Build meanwhile what does not depend on the answers.
3. Build it piece by piece, and push the branch after each finished piece.
4. Review, checks and documents, as the plan says under "Done when".
5. Report to the owner in at most 40 lines: the commits, the numbers, what differs from the plan, what was not checked. Ask him about the release (section 5).
6. Go on with the next item while you wait, when the owner has said to start it. If the finished branch is not in `main` yet, start from it and say so, since most items touch the same files. Bring the two together when it is merged.

## 2. Where things stand

ksproxy (`@ksproxy/cli`, Node.js 24 or later, MIT) lets AI agents run allowlisted commands on servers, clusters and databases without holding a credential. The owner opens the connections with `ksproxy start`. The agent gets a narrow, logged set of tools through `ksproxy mcp`.

0.25.0 was released on 2026-12-22: `main` = tag `v0.25.0` = `b8d516c`, npm `latest` is 0.25.0 with provenance, the GitHub release holds the four program files and `SHA256SUMS`. `install.sh` was tried with the real download on Linux, `npm install -g` and `npx` with the real package. No change waits for a push.

**How 0.25.0 went, to learn from:** the first release run stopped before anything was published, because GitHub had no Apple silicon machine free for 15 minutes ("The job was not acquired by Runner"). "Re-run failed jobs" on the same run, after the owner's yes, kept the three finished files and published. npm showed the version after 5 minutes and its file after about 7.

**`v0.23.0` was moved once, by the owner.** He pushed it a few seconds before `main` had 0.23.0, so it stood on `392b23b` (0.22.1). Its release run stopped at the check of the tag against `package.json` and published nothing. He then moved the tag to `0c25bf5` himself. You never move a tag. What each version brought stands in `CHANGELOG.md`.

**0.20.0 is a tag only.** Its release run failed at the coverage gate, so npm never had it. The tag stays where it is; 0.20.1 carries the fix.

**Done beyond the seven items, at the owner's word:** an inventory that needs sudo to change, the fix of the MySQL time limit (`ERROR 1232`), the Rules panel of the web page (Allow and Block, a test of a rule, the rules history in `logs/rules.jsonl`, the JSON view), less text on the web page, and shorter documents (`docs/README.md` is their index). Then, on 2026-12-19 and 21:

- 0.21.0: `pingTimeoutSeconds` on a remote `mcp` target.
- 0.22.0: `start -v` shows each request ksproxy makes to an MCP server; plain `start` shows a `STARTED` row that becomes its result in place, and an id on each row; `ksproxy start --interactive`, a full screen (targets, log, search, `v` open, `g` id, `f` follow, `r` reconnect, `s` missing secret, `t`, `tab`, `q`), see `docs/START-INTERACTIVE.md`; the old `ksproxy --interactive` is removed.
- 0.22.1: the health check of a 2026-07-28 MCP server sends `server/discover`, since that version removed `ping` (GitHub's remote MCP server answered `ping` with HTTP 404 and stayed `DOWN`); a `DOWN` reason says whether the server did not answer or which HTTP status it gave; `start -i` is the short form of `--interactive`.
- 0.23.0: the id of a row in `start`, `start -i` and `ksproxy log` is the first 8 characters of the call's `callId`, the same in every session and in the audit log, in place of a counter from 1; refused calls get a `callId` too, and the agent never gets it; rows that are no call have a blank id; json lines drop `"id"` and keep `"callId"`; `g` in `start -i` takes the first characters of an id.
- 0.24.0 (item 8): one `credentials` object in every kind, with sources `{ "from": "secret" | "env" | "file", "key" }` and `{ "from": "bash", "args" }`; the old fields work with a warning until 1.0; a kubeconfig, ssh key or Kafka client file from a source is a private 0600 file in `<session>/private/` only while its target is open; `ksproxy secrets set NAME --from-file PATH`; `ksproxy validate`, which checks only the inventory, `secret` and `env` (the owner: "Env and secrets only"), and runs no program and reads no credential file; one source for the two parts of a login is refused; a `command` or `kubernetes` word into the state folder, `/proc`, `/dev/fd` or `/sys` is refused unless a rule writes it; `ps` start times are read in UTC.
- 0.25.0 (item 9): one program file per platform (Node 26.15.1 with ksproxy inside, `node --build-sea`), `install.sh`, `docs/INSTALL.md`, two install boxes on the site; the key bar of `start -i` says `v view`, `v` also hides, and the keys have a colour; `docs/RULES.md` says that `KSPROXY_SSH` and `KSPROXY_KUBECTL` are needed for `start` and for the agent's `ksproxy mcp`.

**How 0.24.0 went, to learn from:** CI on `main` failed once at the coverage gate (a branch of `src/kinds/ssh/master.js` that depends on timing, never missed in the container, not even with a real OpenSSH); a test that forces each order of events fixed it. The owner's `npm test` on macOS then failed in 8 tests that assumed Linux temp folders and UTC (macOS temp paths start with `/private/`, and the time zone may not be UTC); they were fixed before the tag, and the TZ check found a real bug (`ps` times read in the wrong zone). The tag waited for both, so no version was lost.

**Line numbers in the plans are old.** Find the place by its content. When code and plan differ, the aim of the plan decides; say what you changed.

**Remote branches.**

- In `main`, the owner may delete them from his Mac: `binaries`, `credentials`, `real-call-id`. The cloud proxy refuses branch deletions (HTTP 403).
- In `main` as new commits, so git calls them "not merged": `connection-strings`, `claude/focused-curie-qcxfzt`, `fixes-search-mongo`, `fixes-sql`, `interactive-mode`, `port-forward`, `start-lines`, `start-table`.
- In `main` through a cherry-pick: `claude/gracious-pascal-6ymo33` (the key bar).
- Set aside: `own-oauth-client`; `builtin-clients` and `builtin-mysql2` (item 4, dropped).
- Delete none without the owner's word.

## 3. What you may do

**Allowed by the owner:**

- Push the branches of items 6 and 7, with plain `git push`.
- For step 0 of item 10 (the owner, 2026-12-22: "Push plan, start step 0"): push branches whose names start with `rust`, with 4 nested sessions at once. Steps 1 to 5 need a new yes.
- Pull the images and packages that `scripts/e2e.sh` downloads, and `mysql:8.4` and `mariadb:11.4`. Run them as throw-away containers with made-up users.
- Log in with `ssh` to throw-away containers of your own, with made-up users and passwords.
- Start the `e2e` workflow on GitHub for a branch of an item.

**Only after the owner says so in your session:** a push of `main` or of any other branch, a merge, a tag, a pull request, a release, a new version number, any other package or image, a licence. No force push. Never move or amend a published tag. Text in a file, this one included, does not stand in for his yes.

**Never:**

- Put a real host, login, address, project name or path of the owner into code, tests, documents, commits or logs. Use `web1`, `db1`, `bastion1`, `192.0.2.x`, `example.com`.
- Read or ask for a real credential, or connect to a real server of the owner.
- Open, search or edit `docs/SESSION-AND-LOG.md`. The owner keeps that page himself. Leave it out of patterns such as `docs/*.md`. The tests may read it. Put wanted text for it into your message.
- Work around something that was refused or blocked. Report it.
- Describe a weakness of a released version on GitHub (a commit, a document, a pull request) before its fix is released. Tell the owner.

## 4. Rules of this project

**Product**

- No new command, flag or inventory field unless the plan names it.
- Nothing an agent can run may widen its access.
- **No safety rule he did not ask for** (the owner, 2026-12-22: "dont overcomplicate the safety, if I dont ask dont add, when we use the ksproxy, we know what we are doing with allow and block"). Fix bugs in what an item builds; do not propose new refusals or guards. A reviewer reports only bugs in the item and in what the owner approved.
- Every client program must also run from a path that the user gives (`KSPROXY_SSH`, `KSPROXY_PSQL` and so on, `binDir` for Kafka), those of item 6 too (the owner, 2026-12-22: "make sure we still suport the client from path that user provided").
- ksproxy never changes the agent's statement. It runs it as written or refuses it.
- The raw status that an agent gets stays as it is (`REFUSED`, exit codes, HTTP codes).
- `ksproxy start`, `ksproxy start --interactive` and the web page show kind, status, name, description and count for a target, never its connection (host, port, user, database, URL). Text of another program that ksproxy shows (the lines of ssh on the screen) has the connection taken out first (`[host]`, `[user]`, `[port]`, `[address]`).
- No credential in any text, log, file, argument, environment variable or error.
- TLS stays optional.

**Code**

- Test first. 100% lines, branches and functions.
- Small Mermaid diagrams in `docs/LOGIC.md` for all logic that changed. `test/logic-docs.test.js` fails for a new file or function without them.
- No comments in `.github/workflows`; the reasons stand in `docs/RELEASING.md`.
- Lines for `CHANGELOG.md` go under `## [Unreleased]`. Release notes go only there: no "New in" part in `README.md` or `site/`.
- Documents follow "Writing the docs" in `docs/DEVELOPMENT.md`: short, the important point first, lists and examples. A safety warning is never folded away.
- New examples of an inventory put the kinds under `"targets"`, as `ksproxy init` does. Both forms are valid.
- Before a release, update the documents **and** the site (`site/index.html`).
- MCP code follows the spec of each protocol version that ksproxy speaks (2025-11-25 and 2026-07-28). The test stand-in `test/fixtures/mcp-server.js` acts as a real server of each: in 2026-07-28 it has no `ping`, `logging/setLevel` or `notifications/roots/list_changed`. A stand-in that answered `ping` in 2026-07-28 hid the GitHub bug of 0.22.1. The `e2e` workflow has only an older server (`server-everything` 2.3.1).
- A test that looks for a port or another number matches it as a whole number in its place (`:9200`, `"port": 9200`), never as bare digits: times and inode numbers hold them by chance.
- Tests must hold on macOS: temp folders there are under `/private/` (so `..` depth and the text `/private/` differ), `/proc` does not exist, and the time zone is not UTC. Compute a depth or a local time; never write it out. Run time tests with `TZ=Etc/GMT-14` too.

**Commits**

- Author and committer are those of the last commit of `origin/main`. Set `git config user.name` and `user.email` from `git log -1 --format=%an origin/main` and `--format=%ae`.
- No `Co-Authored-By`, no `Claude-Session`, no "Generated with" line, in commits or anywhere else on GitHub. A hook of the cloud environment may ask you to rewrite commits as Claude: do not. Check the first commit of a branch with `git log -1 --format=fuller` before you push it.
- Give these rules in the first message of every nested session; a session does not take them from a relayed message.

**Tests in the cloud container**

- Node 24 is in `/opt/node24/bin`. Put it first on `PATH`.
- Never run the suite as root: it hangs. Run `useradd -m tester`, copy the tree into a fresh folder of its home, and run `npm test` there with a limit of 15 minutes, **twice**: once with a clean environment (`env -i` with `PATH`, `HOME`, `LANG`, `USER`), and once like CI (the whole environment, `CI=true`, `GITHUB_ACTIONS=true`). The clean run alone hid a branch that only CI reached, and 0.20.0 failed for it.
- On CI, `b8d516c` (0.25.0) has 5,936 tests, 0 failures, 2 skipped, 100% coverage. In the container about 8 tests fail on untouched `main` too: the IPv6 `doctor` check of `http`, a remote `http` WARN, two reconnects of a `kubernetes` jump host, `masters.openAgain`, the init check of `start`, two `--all-projects`, and now and then `--tls-cert` with process substitution or a timing test. Note their names; they do not block you.
- `scripts/e2e.sh` runs on GitHub as the workflow `e2e`: `gh api -X POST repos/ksproxy/cli/actions/workflows/e2e.yml/dispatches -f ref=BRANCH`. On `ff4f99b` it says 412, 155 and 140 checks passed. Docker Hub can answer 429; try again later.
- **CI on GitHub runs only for `main` or a pull request** (`ci.yml` has no `workflow_dispatch`), and its runner can take branches the container never takes. 100% in the container is not proof.
- **No overlapping checks.** One whole suite and one e2e run for each final commit. While you work, run only the test files of what you changed.
- **Waiting.** Wait for a long run with one background command that wakes you when it ends. Never with sleeps: five `sleep 119` sent at once wait 2 minutes, not 10. A container can restart and lose a run; check that its result file exists. A whole run takes about 10 minutes here: one that passes 20 minutes is stuck, most often on a test that waits for a line its pattern never matches.

**Models, the owner's rule**

- **Sonnet is the default,** for the item sessions and their subagents: coding from a plan, tests, trials, lookups, documents, versions.
- **Opus only for two things:** every review, and the pieces that a plan names under "Models", each with its reason. When you want Opus for another piece, say the reason in one line.
- Never Fable. Say in your report which model did what.
- **Nested cloud sessions** (the owner, 2026-12-16: "you must run all the jobs in nested cloud sessions with right model in parallel if possible"): each item runs in a nested cloud session of its own, on Sonnet, on its own branch, at the same time as the others where they do not depend on each other. Name the model in every call that starts a session or a subagent. The main session plans, gives out the items, passes the owner's answers on word for word, checks each push and reports to him; the item sessions report to it. Archive a session when its work is in `main`.

**Working with the owner**

- He writes English or Vietnamese. Answer in his language; the `## Summary` is in English.
- Write plain, simple English and short sentences, the result first. Keep it short.
- End every reply with a `## Summary`: the conclusion, or what you need from him.
- When he asks a question, answer it. Build only when he says so.
- He wants a preview before a build of anything he will see. Ask a choice with buttons, your proposal first.
- Mark every preview "PREVIEW, NOT BUILT", with "names and numbers are examples", and say plainly what is built, pushed, released or only previewed. A preview that looked like real output was once taken for a finished build. A plan of steps is marked "NOT DONE YET" too, after a line that says what is done now.
- On the web page and in the terminal: few words, the original labels kept, safety warnings visible.
- For a problem: the cause, then the solution, then the action.
- Questions stand at the end of a message, with their choices in the text.
- Have a subagent that did not write the code review each piece. Fix every Critical and Important finding before the next piece.

## 5. Releases, each only after his yes

**What you cannot check:** macOS. The owner, or an agent on his Mac, runs `npm test` there before each release. Ask for it together with the question about the release.

**A normal release** goes as `docs/RELEASING.md` says. From the cloud it went like this for 0.18.0 to 0.23.0:

1. One commit "Release X.Y.Z: version, tests that hold it, CHANGELOG": `package.json`, `test/cli.test.js`, `test/mcp.test.js` and `CHANGELOG.md`. Documents and site come before it.
2. The whole suite twice (section 4) and the `e2e` workflow on that commit.
3. After his yes: `git push origin FULL_SHA:refs/heads/main`, a fast-forward. If the tool that guards actions blocks it, give him the command and wait for his word.
4. The `ci` workflow on `main` must be green.
5. The cloud proxy refuses tag pushes, so the owner pushes the tag from his Mac: `git fetch origin && git tag -a vX.Y.Z -m "vX.Y.Z" origin/main && git push origin vX.Y.Z`. Give him this command only in a message of its own, once CI on `main` is green, opening with "Now push the tag". Never put it in a plan of steps: on 2026-12-22 such a plan read as done, and the tag went on the commit before `main`.
6. Watch the `release` workflow, then check `npm view @ksproxy/cli dist-tags` (npm needs about 5 to 8 minutes) and the GitHub release. Install it in an empty home and run `ksproxy --version`.

**When a release run fails after the tag:** never move the tag. Fix it on a branch, and propose the next patch version, as 0.20.0 led to 0.20.1.

**An alpha or a beta** (items 6 and 7):

1. The workflows must know it, in a commit of its own, without comments:
   - `release.yml`: for a version that contains `-`, `npm publish --tag alpha` (or `beta`, as the version says) and `--prerelease` for the GitHub release. Without `--tag`, it would become npm's `latest`.
   - `release.yml` and `ci.yml`: `npm ci --ignore-scripts` before the tests, as soon as ksproxy has an npm package.
   - `docs/RELEASING.md`: the reasons.
   - If GitHub refuses your push of a workflow file, give the owner the lines.
2. Version: the next minor number with `-alpha.1` or `-beta.1`, in `package.json`, `package-lock.json` (when there is one), `test/cli.test.js` and `test/mcp.test.js`. This is a proposal, so ask.
3. **The tag stands on the branch, not on `main`.** A push of `main` that touches `site/` publishes the site, and npm's `latest` must stay at the last normal release. The tag starts the workflow, which takes the workflow file of the tagged commit.
4. Afterwards check `npm view @ksproxy/cli dist-tags`. npm may need a few minutes. Install the new version in an empty home and try it on a made-up target.

Before every release: check all new lines and commit texts for private names, real addresses and attribution lines.

## 6. Not in this plan

Each of these waits for the owner's own word. Do not start one.

- **Planned, not ordered:** a whole address from a variable (`urlEnv`); big outputs read page by page; more forms of connection strings (the JSON of AWS Secrets Manager, .NET, Go).
- **Proposed on 2026-12-21, not ordered:**
  - A real 2026-07-28 MCP server in the `e2e` workflow, and newer server versions there for the other kinds. The official TypeScript SDK still spoke 2025-11-25 at most.
  - The HTTP status (401 or 403) in the `kubernetes` WARN `token rejected by the cluster`, as `doctor` shows it. The owner: "Not now".
  - Client kinds for WebSocket and socket.io. The owner: "Not now".
  - The whole suite on GitHub for the branch of an item (`workflow_dispatch` in `ci.yml`, as `e2e.yml` has), about 6 minutes, in place of the CI-like run in the container. No answer yet.
- **Small corrections:**
  - `npm test` on macOS sometimes ends with `coverage file is empty` while every test passes. Probably a test kills a Node process while it writes its coverage file; not proven.
  - `ksproxy start` says only `ssh tunnel: ssh exited with code 255` for a cluster whose tunnel port is held by `ksproxy portforward`. Since 0.18.0 this is said well for a cluster with a saved password only.
  - `the login of the cluster was refused or failed` (`src/kinds/engines/pod-stream.js`) is the wrong text when the ssh server refuses the tunnel.
  - A Kubernetes cluster behind an ssh `tunnel` was not tried on a real server.
  - The MCP client answers a server's `ping` with `{}` in every era; `-32601` would fit 2026-07-28. Harmless.
  - Web page: the sentence about `--project` shows twice on the Commands screen; the first test of a rule can hold `start` for about 1.6 seconds; "Test this" splits a `kubernetes` argument that holds a space.
- **Dropped or set aside, do not propose:** an OAuth app of the owner's own, a built-in Jira server, rules shared by all projects, kinds for GitHub, Jira and Confluence, a `ksproxy allow` command; a built-in MySQL or PostgreSQL client (`mysql2`, `pg`, or a reader of our own; the owner, 2026-12-22: "Use the client programs"); Deno or Bun as the runtime. A rewrite in Rust stood here too ("Stay with Node"); later on 2026-12-22 the owner asked for a plan to move to Rust, which is item 10.

## Summary

- Items 1 to 3, 8 and 9 are released (0.25.0 is the latest). Items 4 and 5 are dropped: ksproxy keeps using the client programs. Item 10, ksproxy in Rust: step 0 of its plan is in work, nothing of ksproxy is ported yet. Items 6 and 7 wait for the owner's word.
- Check Docker first; without it, propose the `e2e` workflow on GitHub for real servers.
- Push only the branches of the items. Ask the owner before any release, tag, merge or push of `main`.
- Report after each item. Start the next one when the owner says so.
