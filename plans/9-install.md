# 9. Install without Node.js: one program file per platform

**Released as 0.25.0 on 2026-12-22.** `docs/INSTALL.md` and `docs/RELEASING.md` on `main` say how it works now; this plan is kept as a record.

Read `HANDOFF-CLOUD.md` first; its sections 3 and 4 bind here. Branch `binaries`, made from `origin/main` (0.24.0, `ff4f99b`).

**Goal:** a user without Node.js installs ksproxy with one line, and gets one program file:

```bash
curl -fsSL https://ksproxy.github.io/cli/install.sh | sh
```

**Why:** today ksproxy needs Node.js 24 and npm. Many who run agents have neither, or another Node version.

**Chosen by the owner (2026-12-22):** single program files (way B), not a script that brings its own Node (way A); no rewrite in another language. Plan approved 2026-12-22.

**Models:** Sonnet for every step. Opus for the review (step 6).

**New, by the owner's word:** the program files on each GitHub release, `SHA256SUMS` beside them, and `install.sh` on the site with two settings, `KSPROXY_VERSION` and `KSPROXY_INSTALL_DIR`. No new command or flag of `ksproxy`; the npm package stays and works as today.

## What ships

- One file per platform on the GitHub release of each version: `ksproxy-darwin-arm64`, `ksproxy-darwin-x64`, `ksproxy-linux-x64`, `ksproxy-linux-arm64` (Linux with glibc), each packed as `.tar.gz`, and `SHA256SUMS`.
- Each file is a Node.js "single executable application": Node's own program with ksproxy inside. About 125 to 155 MB on disk and 45 to 50 MB to download, as step 0 measured.
- `install.sh` (on the site, also in the repository):
  1. finds the system and processor; refuses others with a plain message (Windows: item 7);
  2. downloads the file of the newest release, or of `KSPROXY_VERSION`, from GitHub;
  3. checks it against `SHA256SUMS`;
  4. puts `ksproxy` in `~/.local/bin`, or `KSPROXY_INSTALL_DIR`, and says how to add it to `PATH` if it is not there.
- Update: run the line again. Remove: delete the file.

## What must change in ksproxy

Found by reading `origin/main`; step 0 confirms and finds the rest.

- ksproxy starts itself again as `process.execPath bin/ksproxy.js ...` (`start` and its web page, `src/start.js`, `src/web/process.js`, `src/web/state.js`) and runs `src/ssh-askpass.js` with Node for ssh passwords (`src/kinds/ssh/askpass.js`). Inside a program file there is no `bin/ksproxy.js`: the program starts itself, and tells the part to run in a way only ksproxy uses (named in step 1; not a command for users).
- It reads its own files: `package.json` (version), the web page in `src/web/page/`. Inside a program file they come from the file itself.
- `bin/ksproxy.js` uses a top-level `await`; a bundled program may need it changed.

## For the owner to decide in step 0's report

1. **Build tools.** Node may need a bundler (to make one file of `src/`) and `postject` (to put it into Node's program). Proposal: use Node's own builder if the chosen Node version has it; else `esbuild` and `postject` as pinned `devDependencies`, used only to build the files in CI. Users of npm never install them, and ksproxy keeps no runtime dependency.
2. **Node version inside the file:** the newest LTS that builds it cleanly, or 24 as `engines` says.

## Steps

0. **Trial (Sonnet):** build a program file of `origin/main` on Linux; list every place that breaks; measure size and start time; try the newest Node LTS and 24; report with the two decisions above. Nothing pushed but notes.
1. **Code (Sonnet):** starting itself, the ssh password helper, the web page and the version, inside a program file and from npm alike. Tests: 100% coverage; the npm package behaves exactly as before.
2. **Build (Sonnet):** `scripts/build-binary.mjs` and a CI job on four runners (macOS arm64 and x64, Linux x64 and arm64). macOS files are signed ad hoc (`codesign -s -`), as Apple needs to run them. Each file is tested on its runner: `--version`, `init` in a made-up home, `check`, `validate`, `start` with a `local` target and an MCP call through `ksproxy mcp`, the web page, an ssh password through the helper.
3. **Release (Sonnet):** `release.yml` builds the four files on a tag and adds them and `SHA256SUMS` to the GitHub release it already makes. npm publishing stays as it is.
4. **`install.sh` (Sonnet):** POSIX `sh`, tested against a made-up release served from a local folder, on Linux and macOS in CI.
5. **Docs (Sonnet):** README (the curl line first, npm second), an install page, SECURITY.md (the file holds its own Node; update by running the line again), CHANGELOG.
6. **Review and tests:** Opus review of the whole branch; the suite twice; e2e on GitHub with the Linux program file in place of `node bin/ksproxy.js`; the owner installs it on his Mac with the line before the tag.

Goes out as 0.25.0, after the owner's yes, as every release.

## Left out

- Homebrew (`brew install ksproxy/tap/ksproxy`): needs a repository `ksproxy/homebrew-tap` that the owner makes; a later item if he wants it.
- Windows: item 7. Linux with musl (Alpine): Node's program does not run there.
- Apple's notarization: needs a paid Apple developer account. Without it, a file downloaded with a browser is stopped by macOS; the curl line is not.
- A `ksproxy` command to update itself.

## Done when

- On a Mac and on Linux without Node.js, the curl line installs ksproxy, and `ksproxy start` works with an agent.
- The four files pass their tests in CI; the npm package is unchanged for its users.
- The suite is at 100% twice, e2e is green with the program file, and the Opus review has no Critical or Important finding open.

## Step 0 found (2026-12-22, Sonnet, on `f4dfb05`, Linux x64; nothing pushed)

**Two decisions for the owner, the trial's proposal first:**

1. **Build tools, in CI only:** `esbuild` 0.28.2 as the one pinned `devDependency`, to make one ES module of `bin/` and `src/`; Node's own `--build-sea` puts it into the program, so no `postject`. Other way: no tool at all, Node 26's virtual file system with the files as they are; it works, but `--version` takes 265 ms and that file system is "early development".
2. **Node inside the file:** 26.15.1, the newest LTS. The suite passes on it (5,820 tests, only the container's known failures, 100% coverage). Its Linux program needs `libatomic.so.1`, which slim systems may lack. Other way: Node 24.24.0, with `esbuild` to CommonJS and `postject` 1.0.0-alpha.6; also built, every smoke test passed.

**Build:** `esbuild --bundle --platform=node --format=esm --target=node26`; the SEA config with `mainFormat: module`, `useCodeCache: true`, `execArgv: ["--disable-sigusr1"]`, `execArgvExtension: "env"`, the web page files as assets; then `node --build-sea`. Each platform on its own runner (the code cache is per platform).

**What breaks inside the file, and the fix** (about 40 lines; `src/self.js` with `IN_PROGRAM = sea.isSea()`):

- a. The MCP command line in `mcp-template`, `mcp.json`, `claude mcp add` and `AGENT.md` names `bin/ksproxy.js`: inside the file it is the program alone (`src/start.js`, `src/agent-md.js`).
- b. The same for the commands on the web page (`src/web/state.js`, `src/web/page/agent-text.js`).
- c. The web page process (`src/web/process.js`): the program starts itself with no arguments and `KSPROXY_PART=page`; Node's permission flags go in `NODE_OPTIONS`, each value quoted.
- d. The ssh password helper (`src/kinds/ssh/askpass.js`): `KSPROXY_PART=askpass` and the program.
- e. `startedAsProgram()` in `src/ssh-askpass.js` is true inside one bundled file, so the helper ran twice and hung: it must also check `!IN_PROGRAM`.
- f. `package.json` is imported (`with { type: 'json' }`), not read from disk (`src/mcp.js`, `src/kinds/engines/mcp-client.js`).
- g. The web page files come from `sea.getAsset` (`src/web/page-process.js`).
- The entry reads `KSPROXY_PART`, takes it out of `process.env`, and runs the page, the helper or the CLI. It is a variable, not a command or argument for users.

**Smoke test, Node 26 bundle:** `--version`, `init`, `check`, `validate`, `start` with a `local` target, an MCP call, the web page (`start --view`), `start -i`: all OK. The ssh helper worked against a stand-in socket; a real sshd was not tried.

**Measured** (median of 10 `--version`; from npm 170 to 230 ms): Node 26 ESM bundle 156 MB, `.tar.gz` 49 MB, 90 ms; 122 MB and 43 MB when Node is stripped before the build (stripping after breaks it). Node 24 CommonJS bundle 129 MB, 44 MB, 70 to 85 ms.

**Risks and additions:**

- macOS: sign after the build with `codesign --sign -`; macOS 13.5 or later. Node's docs say a single executable on **macOS x64 (Intel) is "not currently supported"**: test `ksproxy-darwin-x64` on an Intel runner in step 2, or drop it, and ask the owner.
- Linux arm64: glibc 2.28 or later, no Alpine.
- Put Node's `LICENSE` in each `.tar.gz` (Node is shipped inside).
- `install.sh`: replace the file by a rename, then run `ksproxy --version` and say so when a system library is missing.
- `NODE_OPTIONS` reaches the file as it reaches `node`.
- Not tried: arm64, macOS, `--listen` and TLS, `--all-projects`, ssh and kubernetes targets, proxy and CA variables, e2e with the file.

