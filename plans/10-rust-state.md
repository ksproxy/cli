# 10. ksproxy in Rust: the state at the pause of 2026-12-24

**Going on again since 2026-12-24, about 11:00 UTC (the owner: "continue rust").** It was paused earlier that day ("let handoff rust and pause"). Three sessions work on "What the next session does first" below: a trunk and join session (Sonnet), an Opus review of the `rust-musl` mends and of `rust-cases`, and an Opus session for the rest of review 2. Step 5 still needs his yes for each part.

**No Mac job for now (the owner, 2026-12-24: "let dont run te test on mac right now, before release only").** `rust.yml` runs Linux only on a push to `rust`; the macOS job is started by hand before a release. The Mac copy (`rust/mac-tmp.sh`) stays in the local gate. Not proven on a real Mac until then: the `file_limits` mend (a11fb739), the key of the web page under the macOS sandbox, the ssh question helper test.

**Where Node 24 and Node 26 differ, Rust matches Node 26.15.1,** the Node inside the released program (the main session's choice, told to the owner on 2026-12-24; he has not objected). His order of work now: the features of plans 14 and 13 first, in the Node version of today.

Read `10-rust.md` for the plan and `HANDOFF-CLOUD.md` for the rules. This file says only where the work stands.

## State of 2026-12-26, 11:40 UTC: dropped (newest; holds over everything below)

**The owner dropped the Rust version (2026-12-26, about 11:30 UTC): "so let not merge rust, drop it here", then "ok, let drop rust here".** ksproxy stays the Node version. Nothing of Rust is merged into `main` or released, and no branch is deleted. Do not go on with Rust unless he asks.

- **Why, in his words on the way:** "we must have all the node has". The Rust program has every feature, but refuses or reads less in some cases (`rust/DIFFERENCES.md`: old TLS forms and certificates, SOCKS for MCP servers, logins and reviewers, fewer platforms, no web page on Linux before 5.13, deep JSON, dates that are not ISO, the rule time limit, musl name lookup). The install script needs no Node.js already.
- **Joined at the end (the owner: "merge all rust into rust brach or drop it if not qualified"):** `rust` = `rust-trunk-033` = `46a55780`: all of 0.32.0, `main` up to `9c7d409e`, the Mac mends and `rust-docs`. Gate green five ways beside Node 26.15.1 (4679 pass, 0 fail); Opus yes on the Rust commits and on `rust-docs` (Minor points left: two in tests; in `rust-docs`, a plain `v0.33.0` tag would publish the Node program under a CHANGELOG that says Rust); Linux CI green (run 51953562390). Nothing finished and reviewed is outside `rust`. The heads in the next line are those before this join.
- **Heads:** `rust` `3d7dffd3` (all of 0.32.0, gate green). `rust-trunk-033` `156490e5`: `rust` plus `main` up to `9c7d409e` (the folders of `src/`, the language page), the mends of the Mac findings, `rust/STEP5.md`; its last small commits had only their own crates tested, not the full gate. `rust-docs` `2de1c0bd`, not joined. `rust-mac-check` = `3d7dffd3`.
- **Half done and lost with the session (never committed):** `webpki-root-certs` for the CA bundle of `psql`, `mysql`, `sqlcmd`; the web page on Linux reading the whole settings folder; the stable path of `release-rust.yml`. No `rust/PARITY.md`, no `rust-alpha`.
- **Mac, tried today:** the GitHub run 51915776537 on `rust` `3d7dffd3` (Intel): Linux green, macOS 21 tests failed in 7 test programs; 20 were faults of the tests, 1 a rare fault of the program (a child being forked at a stop), all mended on `rust-trunk-033`. The owner then ran the whole suite of `rust-trunk-033` (`f058b33b`) on his own Mac (Apple silicon, Node 24.22.2): 308 test programs ok, 0 failed, and no keychain dialog after the mend (before it, about 30 tests could reach the real keychain of a Mac).
- **His decisions of today, in case the work is taken up again:** the page on Linux may read the whole settings folder; `webpki-root-certs` yes (checked: rustls project, 1.0.12 of 2026-11-10, CDLA-Permissive-2.0); the version would have been 0.33.0, stable, no alpha; no total time limit for the rules of one call; the differences are not accepted.

## State of 2026-12-26, 06:45 UTC (older)

**Rust holds 0.32.0, the newest Node release** (tag `v0.32.0`; npm's `latest`). Node went from 0.29.0 to 0.30.0, 0.31.0, 0.31.1 and 0.32.0 on 2026-12-25, and Rust followed each: leaves `rust-030-*`, `rust-031-screen`, `rust-032-*` from trunks `rust-trunk-030`, `-031`, `-032` (plans `rust/PORT-030.md` to `PORT-032.md`), each leaf with an Opus review.

| Branch | Head | State |
|---|---|---|
| `rust` | `3d7dffd3` | All of 0.32.0. Gate green five ways beside Node 26.15.1 (root, other user with `CI=true`, Mac copy, `TZ=Etc/GMT-14`, `ulimit -n 256` with 16 threads): 4695 pass, 0 fail; random screen sessions seeds 1 to 200 all the same. On GitHub: `rust` on Linux and e2e with the Rust program green |
| `rust-trunk-032` | `63398109` | `rust` plus one test-only mend (`mcpkind/examples/stand_in.rs`) and `PORT-032.md` brought up to date. Goes to `rust` with the next push |
| `rust-docs` | `4b0367af` | The documents as of the stable Rust release, now at 0.32.0 (merge of the tag). Opus review in work. Its `rust/Cargo.toml` still says 0.29.0, so 5 document tests fail there until it joins `rust` |

**Found and mended on the way (2026-12-25):**
- **The order of targets with several projects** was by luck in Rust since `4bbaea11` (2026-12-23); Node's is fixed. Mended (`rust-032-order`): the sessions are polled in project order on one task, the opens stay concurrent. The comparison tests had hidden it by sorting; they no longer sort.
- **The web page kept server names** in the lines: `web/src/state.rs` called `bare` only for one event. Mended.
- **GitHub CI compared beside Node 24, not 26,** and the macOS job would have compared nothing (Node 22). `rust.yml` and `release-rust.yml` now install Node 26.15.1, set `KSC_NODE`, `KSI_NODE`, `KSPROXY_NODE` and `KSC_PROGRAM`, and `rust/tools/compared.sh` fails a run that compared nothing, with another version, or skipped.
- **Tests made certain:** a free port asked by a connection; pipes and "the port is closed now" checks that wait while a forked child of another test still holds a descriptor (on Linux `posix_spawn` returns before the child closes its CLOEXEC descriptors); test folders with a random name in place of the pid (`rust/test-support/names.rs`); a session folder set to 0700 so that umask 0002 passes.
- **Recording rule:** `base` `block.jsonl.gz` depends on the timing of Node's 100 ms regex limit: keep the old file if only that line changed (`rust/answers/README.md`).

**Open:**
- `origin/main` has 3 unreleased commits after `v0.32.0` that move the Node source (`src/start-screen/` to `src/start/screen/` and more: 140 files). Not merged. Rust reads `src/web/page/*`, `src/start-screen/icons.ttf` and `src/kinds/*/index.js` by path, and `screen`'s `beside.rs` finds `install-icons.js` by path: mend those paths at that merge, or the comparison passes and compares nothing.
- Each new Node release needs its port: merge the tag on a new trunk, record anew with Node 26.15.1, `PORT-NNN.md`, leaves, Opus reviews, the gate, then `rust`.
- 5 older merge commits on `rust` (2026-12-22) have another author than the owner. Left: no force push. A squash at the switch-over would drop them.
- `tests/pictures.mjs` in `screen` still draws `canSecret`, which nothing reads: take it out at the next recording.

**For the owner at the end, added on 2026-12-25 (told in the session):** two minor points about the font step of released Node 0.32.0 stay out of GitHub until he decides. New entries of `rust/DIFFERENCES.md`: a name cut in a surrogate pair at 300 units; a `ts` in the log that is no ISO text; a byte that is never valid UTF-8 typed into a search.

**Next, in order:** (1) the Opus review of `rust-docs` and its mends, (2) once, with the owner's yes: the Mac run (`git push origin rust:rust-mac-check`), his own test, then step 5.

## State of 2026-12-24, 23:00 UTC (older)

**Rust holds 0.29.0.** Node 0.29.0 (main `0a1b2738`, tag `v0.29.0`) is npm's `latest`. The port of 0.29.0 was made in 13 leaves (`rust-029-NAME`), each with an Opus review, joined on `rust-trunk-029` (plan: `rust/PORT-029.md` there).

| Branch | Head | State |
|---|---|---|
| `rust` | `0d2a0f14` | All of 0.29.0. Gate green four ways (root, other user with `CI=true`, Mac copy, `TZ=Etc/GMT-14`): 4532 pass, 0 fail. On GitHub: `rust` on Linux green, e2e with the Rust program green. macOS job skipped by the owner's word |
| `rust-trunk-029` | `d312db2c` | `rust` plus the merge of `rust-release` `1567a0bf` (npm launcher, four platform packages, scripts, `release-rust.yml`, `install.sh`, `RELEASING.md`). Reviewed by Opus. Not yet on `rust`. No workflow started, nothing published |
| `rust-tests-certain` | `ef380c5d` | Tests made certain, and one product mend `9d294275` (wire control: the "wait" line of a reconnect at a stop). Opus: product yes; open: the workspace must pass with `ulimit -n 256` and 16 test threads (a Mac's default limit), three Minor, `timeout` in `sql/tests/relay_oracle.rs`. In work |
| `rust-docs` | from `dec24469` | Being updated for 0.29.0 and the release facts; then an Opus review. `site/preview-rust.html` goes before any merge to main |

**Next, in order:** (1) join `rust-tests-certain` after its mends and a confirmation, (2) `rust-docs` review, (3) full gate, check the commits, fast-forward `rust`, Linux CI and e2e, (4) once, with the owner's yes: the Mac run (`git push origin rust:rust-mac-check`), his own test, then step 5.

**For the owner at the end (told as they came up, nothing decided):**
- The differences list (`rust/DIFFERENCES.md`). New with 0.29.0: Rust's TLS refuses forms Node takes (TLS 1.2 with CBC or RSA key exchange, P-521, a host only in the CN, a version 1 certificate with `verify`); this touches cassandra and oracle with their own certificates. With tls `require`, an RSA key under 2048 bits with RSA-PSS fails in Rust (no hand-written RSA-PSS: left as a difference).
- Step 5 choices: platforms that lose support, LICENSE-third-party of about 1.2 MB, musl against glibc; by hand on npm: a first publish of the four platform package names and the trusted publisher on each.
- Not checked anywhere: a real Mac, real cqlsh, sqlcmd, sqlplus and their servers, IPv6, the release workflow (never ran), the arm64 build.
- Two points that hold for released Node 0.29.0 too were told to him in the session and stay out of GitHub until he decides.

**For the day the Node source goes (step 5; found by the Opus review of `rust-docs`, 2026-12-24). None of it is done:**
- Merge `rust-docs` to main only together with the stable Rust release: a push to main that touches `site/` publishes the page at once, while npm's `latest` and `install.sh` still give the Node version.
- `release-rust.yml`: `publish` stops for a version that is not alpha or beta, takes the npm tag from that word, and makes a GitHub prerelease, which `releases/latest` (so `install.sh`) skips. Sending stable tags to it is not enough.
- `src/` cannot simply go: the Rust program includes `src/web/page/*` (`web/src/page_files.rs`); tests read `src/kinds/local/scope.js`, `src/vault-access.js`, `bin/ksproxy.js`; `test/fixtures` stay (the Rust tests run them; some `kind-*.js` import `src/`).
- `scripts/build-rust.mjs`, `pack-npm.mjs`, `test-install.mjs` import `build-binary.mjs`, which imports `src/web/page-process.js`.
- The root `package.json` (bin, files, engines, test, esbuild), `ci.yml`, `binaries.yml`, `scripts/release.sh`, `e2e.yml`'s default, `e2e/driver/tunnels.js` and the runner's Dockerfile, `rust/tools` (`node-tests.sh` takes origin/main; record, replay).
- Tests that read a page and `src/`: logic-docs, examples-doc, own-doc, agent-setup-doc, inventory-targets, web-page-panels, portforward-texts, command-block, command-ping, kafka-block, redis-named, sql-block, ssh-block. Pages that name `test/*-block.test.js`: command, elasticsearch, http, kubernetes, local, mongodb, rabbitmq, redis (`local.md` also names `src/exec.js`). `KINDS.md`, `LOGIC.md` headings, `WEB-PAGE.md`, `DEVELOPMENT.md`.
- `site/install.sh` says "needs Node.js 24"; `docs/RELEASING.md` ("latest stays the Node version"); CHANGELOG lines for the new requirements (the npm launcher needs Node 22.14+ or 23.7+).
- Texts wanted in `docs/SESSION-AND-LOG.md` (the owner's page): a rule's match stops after 400 ms in Rust (100 ms in Node; true, measured); a shown `node ... bin/ksproxy.js` line becomes the path to `ksproxy`.

**How the work is run:** the main session only orchestrates. Work in nested cloud sessions on Sonnet, reviews on Opus, never Fable or Haiku. A leaf owns its files; the trunk session merges. The session limit: archive finished sessions before starting new ones.

## State of 2026-12-24, 15:30 UTC (older)

- `rust` = ca7adf81: `rust-musl`, `rust-e2e` and `rust-cases-more` (which holds `rust-cases`) are joined. Gate before the push: 4,236 pass, 0 fail, 45 ignored, as root, as another user with `CI=true`, in the Mac copy and with `TZ=Etc/GMT-14`. On GitHub: `rust` on Linux green (run 51608830980), `e2e` with the Rust program green (run 51608874394).
- Opus review 2 is complete (calls at once and edited rules; the rules version in the log; the bytes to the client programs, twice): no Critical, no Important. Every commit of today was reviewed by Opus: yes.
- Mended today, Rust now as Node: the name lookup on musl ("Try again"); a bad proxy address stops at start; a proxy login with only a password is left out for fetch; the signal at the time limit of a call (SIGKILL for calls and doctor checks, SIGTERM first for open's checks and probes); times without a zone near a clock change; Retry-After in the asctime form. Tests made certain: the ssh question helper (macOS), the follower, expose_random (69 open files, was 3,000), a freed port, a date table in other zones.
- The Mac job: runs only on a push to the branch `rust-mac-check` or by hand; nobody has pushed that branch. Before a release: `git push origin rust:rust-mac-check`, with the owner's yes.
- Still open in step 4: the owner's own try on his Mac; the Mac run. Five tests take a free port, close it and expect no service (http reach.rs, base resp/tests.rs, kube cluster.rs, wire listen server.rs, ssh stream.rs): can fail by chance, not mended. Two cases without a test: started "the one that removes the old list has it"; doctor "was not looked up" without a helper.
- Measured, Linux x64, against Node 26.15.1: `--version` 2.4 ms (128 ms), idle `start` 17 MB (90 MB), program 35 MB, 12 MB as .tar.gz (156 and 49 MB); musl 34 MB and 12.4 MB.
- For the owner before step 5: `rust/DIFFERENCES.md` (corrected today), first of all the block rule with 1,100 optional groups, which Node stops by its time limit and Rust runs; and the musl points (four POSIX TZ names an hour ahead in winter, two name servers that disagree, 48 of 60 addresses, a directory-service user without HOME).

**The owner, 2026-12-24 about 15:30 UTC: "I will test later once, let complete all the items of the plan".** So his Mac try and the Mac run come once, at the end. In work since then, all on branches whose names start with `rust`, nothing published:

- Node 0.29.0 is on `main` (the ping, kinds of the user's own, cassandra, oracle, mssql, screen changes). Rust gets it: the trunk session merges `main` into `rust-trunk-029`, records the answers anew, writes `rust/PORT-029.md` with the split into leaves (`rust-029-NAME`); then leaf sessions at once, Opus reviews, the join.
- `rust-release`: the launcher, the four platform packages, the build script and the release workflow of section 8. Prepared only.
- `rust-docs`: the documents and `docs/LOGIC.md` for the Rust program, and `site/preview-rust.html` for the owner.
- `rust-tests-certain`: the tests that can fail by chance, and the two cases without a test.
- Each part of step 5 itself (a publish, a tag, `rust` into `main`) still needs his own yes.

## In one look (state at the pause, older)

| Step of plan 10 | State |
| --- | --- |
| 0 to 3: safety net, trunk, the parts, the joins | Done. All of it is on the branch `rust` |
| 4: the root. The program passes `scripts/test-binary.mjs` and `scripts/test-install.mjs` | Done |
| 4: the outside test files (`rust/tools/node-tests.sh`) | Done: only the 3 expected differences |
| 4: Node and Rust mixed on one session folder | Done |
| 4: `e2e` on GitHub with the Rust program | Done on the branch `rust-e2e`: 706 of 706 checks, the same count as 0.28.0 |
| 4: the static Linux program (musl) | Builds and starts; the whole suite on musl has not run |
| 4: CI of `rust` on Linux | Green on b3243b58, with the check of licences |
| 4: CI of `rust` on a Mac | **One test fails** on b3243b58, see below |
| 4: Opus reviews | All yes, but the rest of "what an agent can reach" (review 2) |
| 4: the owner tries it on his Mac | Not done |
| 5: release | Not started. Each part only with his yes |

## Branches on GitHub

| Branch | Head | What |
| --- | --- | --- |
| `rust` | b3243b58 | Everything joined and reviewed. CI ran: Linux green, Mac one failure |
| `rust-musl` | c00cfae3 | The program builds as a static program (76a1a2e5, reviewed by Opus: yes), the mend of the Mac fault (a11fb739) and one error text (c00cfae3), **both not reviewed yet**. **Not in `rust` yet** |
| `rust-e2e` | ab904486 | `rust` plus `rust-musl` plus the input `rust` of `.github/workflows/e2e.yml`. **Not in `rust` yet** |
| `rust-cases` | 43f662f | Tests that the comparison with the old suite found missing. **Not in `rust` yet** |

Older trial branches are still there and can go when the owner agrees: `rust-app-trial`, `rust-app-join2`, `rust-mac-*`, `rust-lock`, `rust-output-probe`, `rust-npm`, `rust-start-rows`, `mac-check`.

**Never merge `rust-start-rows` from 84edad9 on:** its history holds 80 MB of measuring files. `rust-start-rows2` replaced it and is in `rust`.

Five older merges in `rust` name another author than the owner (92cdbbf, 69c8c94, 755ce8f, f856428, fcd0ecc). He knows. They must not reach `main` at step 5, and `rust` is never force-pushed: step 5 needs a way that leaves them out.

## The one failure on a Mac

- **Test:** `file_limits::tests::the_cases_of_a_mac_of_the_javascript`, `rust/crates/base/src/file_limits.rs`, the assert inside `if cfg!(target_os = "macos")`. Run 51492039491: 4,109 passed, 1 failed.
- **The JavaScript is right:** the same case passes on a Mac in `test/private-files-protect.test.js`.
- **Cause, as the main session read it:** the order of the list of state folders. `src/secret-file.js` makes real, second path of real, written, second path of written. `LimitsChecker::on_platform` makes real, written, then the two second paths. The names of known folders are kept first-come, so the order decides the name, and with the state folder written in other letters the wrong one wins.
- **Mended on `rust-musl` (a11fb739),** with a test that fails on Linux too. Not reviewed by Opus yet, and not run on a real Mac yet.

## What the next session does first

1. Read the reports of the sessions at the pause (below).
2. Have Opus review a11fb739 and c00cfae3 of `rust-musl`. `rust-e2e` holds only 76a1a2e5 of it: merge the newer head in.
3. Before a join into `rust`, for each branch: nothing new over 2 MB, 84edad9 not inside, every commit by the owner's name, no attribution line.
4. Join `rust-e2e` (it holds `rust-musl`) and `rust-cases` into `rust` in one push. CI runs only on such a join, never for a single part.
5. The gate before the push: `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked --no-fail-fast` as root, once as another user with `CI=true`, and once in the Mac copy (`cd rust && ./mac-tmp.sh cargo test --workspace --locked --no-fail-fast`).
6. Watch the Mac job. One point to look at: the key of the web page is made after the lock of the page, and since `rust-musl` its random bytes come from another call of the system.
7. The whole suite on musl, and the list of what differs for a user (names of hosts, users from a directory service, time zones).
8. The rest of Opus review 2.
9. Then the owner's own try on his Mac, and step 5 with his yes.

**If the features of plans 13 and 14 are released in Node first,** the Rust version must get them before its release: the recorded answers in `rust/answers/` are of 0.28.0 and are made anew from the new release.

## Open questions for the owner about Rust

1. May the web page on Linux read the whole configuration folder of ksproxy, or only the inventory? With "only the inventory", an editor that saves by replacing the file makes the page say "cannot read the inventory" until the next start, unless `start` gets extra code.
2. The package `webpki-root-certs`: asked, not answered. Add nothing before his yes.
3. One time limit for all rules of one call: not without his word.
4. The list of differences that a user can notice (`rust/DIFFERENCES.md`, 54 entries) goes to him before a release.
5. Step 5: the platform packages on npm, the licence texts, platforms that lose support, the old trial branches.

## For step 5, noted on the way

- `docs/` and the site change first; the site needs a preview for the owner.
- `@ksproxy/cli` stays, with four platform packages; an alpha on npm first; Linux as static musl programs.
- The versions in `package.json` and `Cargo.toml` must match. Release builds set `AWS_LC_SYS_USE_SYSTEM=0`.
- No profile may set `panic = "abort"`.
- Three tests of the web page need golden files from the session that removes `src/`: `agent-text.json`, `log-fields.json`, `program-words.json`.
- `rust.yml` could run `wipe.rs` with `--release` too.

## The sessions at the pause

Each was told to push what is whole, report and stop. Their reports are added below when they come.

### Trunk (crate `ksp-base` and the static build), stopped, nothing unpushed

- `rust-musl` c00cfae3. The state list is in the order of the JavaScript now. Also mended there: a link that cannot be read keeps its name. The gate ran for `ksp-base` and `ksp-wire` only (828 pass on Linux and in the Mac copy); the whole suite did not run on these two commits.
- **The whole suite on musl,** as root with `CI=true`, on 76a1a2e5: 4,179 pass, 0 fail, 45 ignored. Not run as another user.
- **A fault that is not mended:** `rust/crates/base/src/http/tcp.rs:95` knows a name lookup that should be tried again only by the text of glibc ("Temporary failure"). musl says "Try again", so such a lookup is reported as a name that does not exist. Mend it first: match both, test first.
- **What differs on musl for a user,** to tell the owner before a release:
  - Two name servers where the first knows a name and the second says it does not exist (split DNS, a VPN): musl fails, glibc finds the name.
  - musl gave 48 of 60 addresses of one name.
  - `TZ=EST5EDT` is an hour off in winter; other zone names are the same.
  - A user from a directory service (LDAP, SSSD) with `HOME` unset: musl reads only `/etc/passwd`, so the home folder is not found. Not tried.
- **Not measured:** memory, the time of rules, deep stacks, the terminal by hand.

### Opus review 2 ("what an agent can reach"), stopped

It reviewed the commit eb7e5eaf of `rust-app-trial`, which is older than `rust`. It said it ran as `claude-opus-4-8`.

- **Yes, Rust answers as Node:** about 3,500 hard `ksproxy check` calls over all 14 kinds; the bytes on the wire end to end for `http`, `elasticsearch`, `rabbitmq` and `redis`; the arguments and input of the programs of `command`, `ssh`, `local` and `kubernetes`.
- **Two small findings, both known:** the page of Rust wants pipes as its input and output, which `start` always gives; the locked page can see the size, dates and link target of any file, never its contents (it is in `rust/DIFFERENCES.md`).
- **Not done, in this order for the next reviewer:**
  1. The reviewed calls end to end: two at once, a late answer, an answer meant for another call, and a rule that is edited between the decision and the run. This is where a call could be decided under one set of rules and run under another.
  2. The rules version in the log against the rules that decided.
  3. The arguments and input that reach `psql`, `mysql`, `mongosh` and the Kafka programs through `start` and `mcp`. The decisions are covered; the bytes are not.

### Comparison with the old tests (`rust-cases`), stopped, nothing unpushed

- `rust-cases` 43f662f: 14 commits, tests and `CASES` files only. Not reviewed by Opus.
- The four missing tests are written and pass.
- Compared case by case: the private files, the vault, `allow`, `block`, trust, the ssh question helper. The file `guard` is left out.
- **Not covered in Rust yet:** a CA that expires soon in `doctor` (no clock to set), three cases of started programs (they need a folder that cannot be written or a broken `ps`), and a few small texts of `doctor`.
- One difference in a text only: when the ssh question helper breaks, both versions end the login, with other words.
- Runs at 35ffff7: 4,203 pass as root; 4,202 pass and 1 known Linux-only failure in the Mac copy. After the last commit only two crates ran again.
- **Next:** correct one line of `CASES-all.md` that says the ssh question helper has no file, join the branch into `rust`, and see `private_files_mac.rs` pass on a real Mac.
