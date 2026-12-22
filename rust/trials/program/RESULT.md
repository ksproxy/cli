# Trial 0d: the program file and npm

**Linux x64, Linux arm64 and Intel macOS build and install; Apple silicon was NOT tried (no machine in three tries; a fourth was cancelled while waiting).**

Nothing was published. All package names are made up (`@example/tool`, `@example/tool-PLATFORM`).

## Asked

Show that a Rust program can be built for the four platforms and installed with `npm install -g` and `npx` ("make sure the npx and npm still able to install").

## Run

- Workflow `rust-npm`, run `51081025648` (commit `097bd8d`) and run `51087452327` (commit `153079c`). Three platforms passed in both. Both times the `aarch64-apple-darwin` job ended after 15 minutes without a machine ("The job was not acquired by Runner"), so "pack all four" was skipped and both runs show as failed. The failed jobs of run `51087452327` were then run again (attempt 2, 15:16 UTC): no machine again.
- Then a review asked for corrections (launcher, packing, this file). They passed in the container and in run `51100227715` (commit `46287da`) on Linux x64, Linux arm64 and Intel macOS, with Node 24 and 26. In that run the Apple silicon job was still waiting when the run was cancelled from the `@ltmin` account after 11 minutes; "pack all four" did not run. No run was started again.
- In the container first: Linux x64, Node 24.24.0 and 26.15.1, pnpm 10.28.0, yarn 1.22.22.
- The program: `tokio`, `hyper`, `rustls`, `serde_json`, `libc` (48 crates on Linux x64, `Cargo.lock` committed). `fetch https://example.com` answered 200 on every platform that ran.

## Builds

| Platform | Runner | Build time | Size | Check |
| --- | --- | --- | --- | --- |
| `x86_64-unknown-linux-musl` | `ubuntu-24.04` | 40 to 42 s | 2,331,472 bytes | static (`file`, `ldd`) |
| `aarch64-unknown-linux-musl` | `ubuntu-24.04-arm` | 32 to 38 s | 1,970,496 bytes | static (`file`, `ldd`) |
| `x86_64-apple-darwin` | `macos-15-intel` | 113 to 114 s | 2,011,096 bytes | `codesign --verify` passed |
| `aarch64-apple-darwin` | `macos-15` | not tried | not tried | not tried |

- **An older system was not tried.** Only images that `scripts/e2e.sh` downloads may be used. Both Linux files ran in `redis:7-alpine` and `postgres:17-bookworm` (run `51087452327`): version, standard input and output, exit code, one HTTPS request.
- Against that rule: run `51081025648` had already pulled `debian:11` and `alpine:3` on GitHub (no login) before the correction arrived. Both Linux files passed there too.
- The runners have Rust 1.100.1. The trial pins 1.97.0 with `rust-toolchain.toml` (`rustup toolchain install` reads it). Proposal: pin the same way, in `rust/rust-toolchain.toml`.

## Installs

Served by `registry.mjs`, about 30 lines of this trial, so no registry package was needed. Same results with Node 24 and Node 26.

| Way | Linux x64 | Linux arm64 | macOS x64 | macOS arm64 |
| --- | --- | --- | --- | --- |
| `npm install -g` | ok | ok | ok | not tried |
| old agent line `node --disable-sigusr1 PATH/bin/ksproxy.js mcp` | ok | ok | ok | not tried |
| `npm install -g --ignore-scripts` | ok | ok | ok | not tried |
| `npx`, and with an empty cache | ok, note 1 | ok, note 1 | ok | not tried |
| `npx --ignore-scripts` | ok, note 1 | ok, note 1 | ok | not tried |
| `npm install -g --omit=optional` | installs and works, note 2 | same | same | not tried |
| `npx --omit=optional` | clear message, exit 1 | same | same | not tried |
| `npm install --omit=optional` in a project | clear message, exit 1 | same | same | not tried |
| platform package removed afterwards | clear message, exit 1 | same | same | not tried |

"ok" means: version, exit code 7 passed on, lines echoed, SIGTERM ends the program. For the `npm install -g` ways also: the program is the very process that was started, so no `node` stays beside it.

- **Note 1, `npx` keeps processes.** `npm exec` (a `node` process) stays beside the program, on Linux with a `sh` too. SIGTERM sent to `npx` alone ends `npx` but not the program on Linux; the program ends when its standard input closes. Today's ksproxy 0.25.0 did the same in the container. On macOS SIGTERM did reach the program. So "no node process stays" holds for installed ksproxy, not for `npx`.
- **Note 2.** npm 10 and 11 install optional packages of a global install even with `--omit=optional`. So the message cannot show there, and nothing is broken.
- **Without `process.execve`** (made by removing the function): one `node` process stays, SIGTERM and the exit code are passed on. Node 24 and 26 both have the function.

### What the launcher says (after the review; Linux x64, Linux arm64, Intel macOS)

Each ends with exit code 1. Each repair named here was run and worked.

| Cause | It says |
| --- | --- |
| system or processor without a program file | the name of it, and the four that have one |
| package missing, `npx` | remove the folder `.../_npx/HASH` and run `npx` again |
| package missing, `npm install -g` | run `npm install -g @example/tool` |
| package missing, project | run `npm install --include=optional @example/tool` in this project |
| package missing, pnpm or yarn | install it again with its optional packages (not tested) |
| platform package of another version | both versions, and the repair |
| no run permission or `noexec` | the path of the file (`noexec` itself not tried) |

`npx NAME@latest` is **not** a repair: when the broken run used the same words, `npx` used its cached folder again.

`pack.mjs` now writes `cpu` on the main package, `repository` and public access on all five, and `preferUnplugged` on the platform packages (for Yarn 2 and later, not tried).

### pnpm and yarn (container, Linux x64, Node 24)

| Way | Result |
| --- | --- |
| `pnpm add` in a project, `pnpm dlx` | ok; `dlx` keeps a `node` process, as `npx` does |
| `yarn add` in a project (1.22.22) | ok |
| `yarn` 2 or later, with corepack | not tried: this session's network refuses `repo.yarnpkg.com` |
| `pnpm add -g`, `yarn global add` | work (tried by hand, before an update). The launcher path of `pnpm -g` holds the version: an agent line with that path keeps running the old one after an update, as today |

## Found on the way

1. **`ring` or `aws-lc-rs`.** `rustls` uses `aws-lc-rs` unless told otherwise. It did not link for Linux musl without a musl C compiler (`musl-tools`), which I did not install. The trial builds with `ring` and the normal `gcc`. `rustls` 0.23.49 marks `ring` as deprecated: no post-quantum key exchange. `aws-lc-rs` built on Intel macOS: 4,232,972 bytes (about 2 MB more), 163 to 210 s for the whole build.
2. **`ring` with `gcc` for musl** compiles C against the glibc headers. It linked and ran here, but a release build should use a musl compiler.
3. **Signals come through from Node.** The launcher is started with `--disable-sigusr1`, so the program starts with SIGUSR1 blocked, and with SIGXFSZ and SIGPIPE ignored (SIGPIPE also because Rust itself ignores it). The Rust program must set these right at its start, or the programs it starts may inherit them.
4. **A broken program file gets no ksproxy message.** Cut to 8 bytes: `process.execve` ends Node with a stack trace (abort on Node 24, exit 1 on Node 26). Cut to 1 MB: no text at all, a crash on Linux (exit 139) and a kill on macOS (`SIGKILL`).
5. **Artifacts may lose the run bit.** `upload-artifact` says it does not keep file modes, so `pack.mjs` sets `755` again. Not seen here: the job that downloads the files never ran.

## Notes for the real build

- **A platform package that is not on npm yet:** npm installs the main package without a word, and `npx` then stays broken from its cache. So the release workflow must not publish the main package until all four can be downloaded, and it must check "already on npm" for each package.
- **`mcp-template` prints Node's path and the script path** (`src/cli.js:814`, `src/start.js:2243`). The launcher must tell the Rust program both.
- **Licences of `aws-lc-rs`** (by AWS): `aws-lc-rs` 1.20.0 is `ISC AND (Apache-2.0 OR ISC)`; `aws-lc-sys` 0.48.0 is `ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0)`.

## Packages beyond the plan's list

| Package | Who | Newest release | Licence | Used |
| --- | --- | --- | --- | --- |
| `http-body-util` 0.1.5 | hyperium, the authors of `hyper` | 2026-08-12 | MIT | to read an HTTP body |
| `ring` 0.17.14 | Brian Smith | 2025-03-11 | Apache-2.0 AND ISC | cryptography of `rustls` in this trial |

## Open questions for the owner

1. **Which cryptography library?** Proposal: `aws-lc-rs` (the default of `rustls`, post-quantum, what Node 26 offers too), with the package `musl-tools` installed in the two Linux build jobs. This needs your yes for that package. Then build the two Linux files with it once, before the trunk.
2. **SIGTERM under `npx`.** Proposal: leave it. It is npm's doing and the same today; agents close standard input when they stop.
3. **`--omit=optional` on a global install.** Proposal: change the text of section 8 of the plan: the message shows for `npx`, project installs and other systems.
4. **Licences of the crates.** MIT, Apache and BSD ask that their texts go with the program. Proposal: the release workflow writes them into each platform package and `.tar.gz` (for example with `cargo-about`, a build tool to be looked up and approved).
5. **A broken program file.** Proposal: leave it; npm verifies what it downloads, so it takes a later damage.

6. **Apple silicon.** Three tries on 2026-12-22 between 14:22 and 15:31 UTC got no machine, and a fourth at 15:46 was cancelled while waiting. Proposal: run the workflow of run `51100227715` again (it has the corrected files) on another day, before gate 0.

7. **Other Linux processors** (armv7, riscv64) can run ksproxy today with Node, and lose that: there is no program file for them. Is that acceptable? Proposal: yes, and add one when someone asks.

## Not tried

A `noexec` disk, the repair text of pnpm and yarn, Yarn 2 and later with `preferUnplugged`. Apple silicon (build, signature, installs). Packing the four real files together (only one real file with three stand-ins). An older Linux system. The release workflow itself (publish order, waiting for npm), `install.sh` with a Rust file, a real registry, macOS Gatekeeper on a file downloaded with a browser, older macOS versions, `yarn` 2 or later.
