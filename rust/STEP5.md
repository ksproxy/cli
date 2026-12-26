# Step 5: the release of the Rust program and the end of the Node source

**Rust is dropped (2026-12-26); this list is what a release would have needed.** Nothing below is released, and
nothing of Rust goes to `main`. The list was written from Node 0.32.0 plus `main` up to the folders of `src/` and the word
test. Sources: `plans/10-rust-state.md` on `handoff`, checked against this tree.

- **[yes]** needs the owner's yes, each time.
- **[now]** could have been prepared on a `rust*` branch, without publishing anything.

## A. Questions to answer first

The owner answered some of these on 2026-12-26 (questions 1 to 4, and stable 0.33.0 with no alpha): see the section
"dropped" of `plans/10-rust-state.md`.

1. [yes] The web page on Linux: may it read the whole configuration folder, or only the inventory? With "only the
   inventory", an editor that saves by replacing the file makes the page say "cannot read the inventory".
2. [yes] The package `webpki-root-certs`: add it or not. Nothing is added before the answer.
3. [yes] One time limit for all rules of one call: yes or no.
4. [yes] Read `rust/DIFFERENCES.md` and accept it. First: Rust's TLS refuses forms that Node takes; a rule that Node
   stops by its time limit and Rust runs.
5. [yes] Accept what differs on the static (musl) program: two name servers that disagree, 48 of 60 addresses, four
   POSIX time zone names an hour off in winter, a directory-service user without `HOME`.
6. [yes] Platforms that lose support, the licence texts (`LICENSE-third-party`, about 1.2 MB), musl against glibc.
7. [yes] The two points about released Node 0.29.0 and the two about the font step of 0.32.0, kept out of GitHub.

## B. To prepare

1. [now] Keep up with `main`. Each new Node release is ported first (trunk, record with Node 26.15.1, leaves, reviews,
   gate).
2. [now] `rust-docs` is joined into `rust` (the pages and `site/` of the Rust program). It would be published only with
   the release (C5).
3. [now] A preview of the site for the owner.
4. [now] `release-rust.yml`: a path for a stable version. Today `publish` stops unless the version is alpha or beta,
   takes the npm tag from that word, and makes a GitHub prerelease, which `releases/latest` (so `install.sh`) skips.
5. [now] Move what the Rust program takes from `src/`: `src/web/page/*` (`web/src/page_files.rs`) and
   `src/start-screen/icons.ttf` (`screen/src/install_icons.rs`). `scripts/build-icons.py` reads `src/kinds/icons.js`
   and writes the font; give it a list that stays.
6. [now] Give the Rust tests that read `src/` or `bin/` another source, or drop the case: `screen` `view/tests.rs`
   (`kinds/icons.js`, `log/audit.js`), `local` `scope/tests.rs` (`scope.js`), `secrets` `both.rs` (`vault-access.js`),
   `start` `support/compare.rs` (`bin/ksproxy.js`), and every test that runs Node beside Rust.
7. [now] `test/fixtures` stay (the Rust tests run them). Some `kind-*.js` import `src/`; rewrite or drop those.
8. [now] Golden files for the three web page tests: `agent-text.json`, `log-fields.json`, `program-words.json`.
   None exists. `test/golden/` stays.
9. [now] Port the word test of `docs/LANGUAGE.md` to the Rust texts, before `src/` goes.
10. [now] The scripts: `build-rust.mjs`, `pack-npm.mjs`, `test-install.mjs` import `build-binary.mjs`, which imports
    `src/web/page-process.js` and `src/start/screen/install-icons.js`. Move what they need out of it.
11. [now] A way past the five merge commits on `rust` with another author (`92cdbbf`, `69c8c94`, `755ce8f`, `f856428`,
    `fcd0ecc`). They must not reach `main`, and `rust` is never force-pushed: a squash, or a new branch with the tree.
12. [now] Draft the CHANGELOG lines for the new requirements (the npm launcher needs Node 22.14+ or 23.7+).
13. [now] `rust.yml` could also run `wipe.rs` with `--release`.
14. [now] Five tests take a free port, close it and expect no service (http `reach.rs`, base `resp/tests.rs`, kube
    `cluster.rs`, wire `listen/server.rs`, ssh `stream.rs`): check which still can fail by chance.

## C. Release, in this order

Seen on a Mac: the GitHub run 51915776537 on `rust` 3d7dffd3 (Intel) had Linux green and 21 tests failed on macOS; 20
were faults of the tests and one a rare fault of the program, all mended after it. The owner then ran the suite of
f058b33b on an Apple silicon Mac (Node 24.22.2): 308 test programs ok, 0 failed. Never checked: real `cqlsh`,
`sqlcmd`, `sqlplus` and their servers, IPv6, the Linux arm64 build and the release builds for arm64.

1. [yes] CI on Linux (runs on each push of `rust`) and `e2e` with the Rust program.
2. [yes] npm, by hand: a first publish of the four platform package names, and the trusted publisher on each.
3. [yes] An alpha first: version in `package.json` and `rust/Cargo.toml` (they must match), tag on the branch, the
   `release-rust` workflow (it never ran). Build with `AWS_LC_SYS_USE_SYSTEM=0`; no profile sets `panic = "abort"`.
4. [yes] Try the alpha from npm in an empty home; check `npm view @ksproxy/cli dist-tags`.
5. [yes] The stable release: `rust` into `main` without the five merges, together with the documents and the site
   (a push to `main` that touches `site/` publishes the page at once), then the tag, pushed from the owner's Mac.
6. [yes] Check the GitHub release, `install.sh` and npm's `latest`.

## D. The end of the Node source, after the stable release works

1. [now] Prepare the change on a branch; [yes] merge it.
2. Remove `src/`, `bin/` and the Node tests of `test/*.test.js`. Tests that read a page and `src/`:
   `agent-setup-doc`, `command-block`, `command-ping`, `docs-contents`, `examples-doc`, `inventory-targets`,
   `kafka-block`, `kube-routes`, `language`, `local-named`, `local-programs`, `logic-docs`, `own-doc`,
   `portforward-cluster-start`, `portforward-texts`, `redis-named`, `sql-block`, `ssh-block`, `web-page-panels`.
3. The root `package.json` (`bin`, `files`, `engines`, `test`, `esbuild`) and `package-lock.json`.
4. Workflows: `ci.yml`, `binaries.yml`, `release.yml` go or change; `e2e.yml`'s default is the Rust program.
   `e2e/driver/tunnels.js` imports `/opt/ksproxy/src/kinds/engines/tunnel.js`; the runner's Dockerfile.
5. `scripts/release.sh`, `scripts/build-binary.mjs`, `scripts/test-binary.mjs`.
6. `rust/tools` (`node-tests.sh`, `record.sh`, `record.mjs`, `replay.mjs`, `compared.sh`) and the Node variables of
   `rust.yml` and `release-rust.yml`. `rust/answers/` stays as the fixed record; nothing is recorded again.
7. Pages that name `src/` or `test/*.test.js`: `DEVELOPMENT.md`, `KINDS.md`, `LOGIC.md` (headings), `LANGUAGE.md`,
   `RELEASING.md` ("latest stays the Node version"), `WEB-PAGE.md`, and `docs/kinds/` command, elasticsearch, http,
   kubernetes, local, mongodb, rabbitmq, redis.
8. Requirements in `site/install.sh` and `docs/INSTALL.md` ("Node.js 24 or later").
9. [yes] Texts wanted in `docs/SESSION-AND-LOG.md`, which the owner writes: a rule's match stops after 400 ms in Rust
   (100 ms in Node); a shown `node ... bin/ksproxy.js` line becomes the path to `ksproxy`.
10. [yes] Delete the old trial and leaf branches (the cloud proxy refuses; from the owner's Mac). Never merge
    `rust-start-rows` from `84edad9` on.
