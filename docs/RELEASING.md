# Releasing ksproxy

**Contents**

- [One-time setup](#one-time-setup)
- [First release (by hand)](#first-release-by-hand)
- [Later releases](#later-releases)
- [Release of the Rust program](#release-of-the-rust-program)
- [Pinned actions](#pinned-actions)
- [Why the workflows look the way they do](#why-the-workflows-look-the-way-they-do)
  - [All workflows](#all-workflows)
  - [ci.yml](#ciyml)
  - [binaries.yml](#binariesyml)
  - [release.yml](#releaseyml)
  - [pages.yml](#pagesyml)
  - [e2e.yml](#e2eyml)
  - [rust.yml](#rustyml)

## One-time setup

1. Create the GitHub repository `ksproxy/cli` and push `main`.
2. In the repository settings, open **Pages** and set the source to **GitHub Actions**. The `pages` workflow then publishes `site/` to https://ksproxy.github.io/cli/.
3. Publish the first version by hand (next section).
4. After the package exists on npm, open the package settings for `@ksproxy/cli` and add a **Trusted Publisher**: provider GitHub Actions, owner `ksproxy`, repository `cli`, workflow file `release.yml`. No environment name.

## First release (by hand)

From a clean checkout of `main` with `package.json` at the version to publish and a matching CHANGELOG entry, once the remote is added (`git remote add origin git@github.com:ksproxy/cli.git`) and you are logged in to npm (`npm login`):

```
scripts/release.sh --dry-run
scripts/release.sh
```

The dry run performs every check and prints the package contents without changing anything. The real run repeats the checks, asks you to type the version, then publishes to npm, creates the tag if it does not exist, and pushes `main` with the tag. It refuses to continue when the working tree is not clean, the branch is not `main`, the remote does not match `repository.url`, the CHANGELOG has no entry, the checkout is behind the remote, the tests fail, or the package would contain anything other than `bin/`, `src/`, the README, the licence and the changelog. If the version is already on npm it skips publishing and only tags and pushes, so it is safe to run again after a failed push.

What it does, by hand:

```
npm test
npm pack --dry-run
npm publish --access public
git tag -a v0.1.0 -m "v0.1.0"
git push origin main --follow-tags
```

The tag is pushed together with `main`, so the `release` workflow also starts for `v0.1.0`. It asks npm whether that version is already published; because you just published it by hand, it skips its own publish step, builds the program files and creates the GitHub release with them. The same check keeps a re-run for an existing tag from publishing to npm twice.

## Later releases

1. Bump `version` in `package.json`.
2. Add a CHANGELOG entry for the version and update the link at the bottom.
3. Commit and push to `main`.
4. Tag and push the tag:

   ```
   git tag -a vX.Y.Z -m "vX.Y.Z"
   git push origin vX.Y.Z
   ```

The `release` workflow first builds and tries the program files of the four platforms. It then runs the tests, checks that the tag equals `v` plus the version in `package.json`, publishes to npm with provenance through Trusted Publishing (no token is stored in the repository), and creates the GitHub release with generated notes, the four `ksproxy-PLATFORM.tar.gz` and `SHA256SUMS`. `site/install.sh` downloads from there.

## Release of the Rust program

## Pinned actions

Every `uses:` in the workflows is pinned to a full commit SHA. Look the tag up again and update both the workflow files and this table when bumping.

| Action | Tag | Commit SHA |
|---|---|---|
| `actions/upload-artifact` | v7.0.2 | `cf430e030ddbb5b0abf93d22962f4752f3646cd9` |
| `actions/download-artifact` | v8.0.2 | `9000827ccba6bdab643e8b6fd33ac0654aef8333` |
| `actions/checkout` | v7.0.1 | `3d3c42e5aac5ba805825da76410c181273ba90b1` |
| `actions/setup-node` | v7.1.0 | `949feb2413d6458794dcd2491c4babbbce0c15c1` |
| `actions/configure-pages` | v6.0.0 | `45bfe0192ca1faeb007ade9deae92b16b8254a0d` |
| `actions/upload-pages-artifact` | v5.0.0 | `fc324d3547104276b827a68afc52ff2a11cc49c9` |
| `actions/deploy-pages` | v5.0.1 | `368f82528645a54fb793d4d04e342629a3f51346` |

Resolved from the public GitHub API on 2026-11-20 (latest release of each action; all tags pointed directly at commits). The two artifact actions were read from the releases pages of their repositories on 2026-12-22.

## Why the workflows look the way they do

The workflow files carry no comments; the reasoning is here.

### All workflows

- Top-level `permissions: contents: read`. The default token is read-only; a job widens it only for what it needs.
- No `pull_request_target`. Nothing here needs to run with write access on code from a fork.
- `persist-credentials: false` on checkout, so the token is not left in the git config of the runner.
- Actions are pinned to commit SHAs because tags can be moved.
- Event data such as the tag name is never interpolated into a `run:` script. It is passed through `env:` and read as a shell variable, which prevents script injection.

### ci.yml

- Triggers on push to `main` and on pull requests. Pull requests from forks run with a read-only token. A change that touches only `site/**` does not start it; the `pages` workflow covers the homepage.
- It is kept small on purpose: two jobs on `ubuntu-latest`, side by side, and no macOS job, since a macOS runner counts ten times in a private repository.
- The job `test` runs on Node 24, the minimum in `package.json`, with the coverage gate (`npm test`, which fails below 100% lines, branches and functions).
- The job `test on Node 26` runs the same tests on Node 26, which the program files hold. It runs `npm run test:plain`, without the gate, because coverage accounting differs slightly between versions and a counting difference should not fail a correct build.
- macOS is not tested on GitHub. It is tested on your own machine: `scripts/release.sh` runs `npm test` before every publish, and two tests exist only for macOS.
- The concurrency group is per workflow and ref and cancels superseded runs.
- There is no install step because the package has no dependencies. `esbuild`, the one `devDependency`, only builds the program files, and no test loads it.

### binaries.yml

Builds the program file of each platform and tries it (`scripts/build-binary.mjs`, `scripts/test-binary.mjs`).

- Starts on a push to the branch `binaries`, and by `workflow_call` from `release.yml`. Each runner keeps its packed file as an artifact, only after it was tried.
- One runner for each file, as the program holds compiled code of its own platform: `macos-15` (Apple silicon), `macos-15-intel` (Intel; GitHub retires it in November 2027), `ubuntu-24.04` and `ubuntu-24.04-arm`. `fail-fast` is off, so one platform that fails does not hide the others.
- Node inside the file is the version that `scripts/build-binary.mjs` names (26.15.1), downloaded from nodejs.org and checked against its `SHASUMS256.txt`. The runner's Node 24 only runs the scripts.
- `npm ci --ignore-scripts` installs `esbuild` at the version and hash of `package-lock.json`. Its install script is not needed.
- `test/install-script.test.js` runs `site/install.sh` against a made-up release on each runner too, as `ci.yml` runs it on Linux only and macOS has another `sh`, `tar` and `shasum`.
- `scripts/test-install.mjs` then installs the built `.tar.gz` with `site/install.sh`, with a stand-in `curl` for the release, and runs the installed `ksproxy --version`.
- The file is tried as it is packed: the `.tar.gz` is unpacked, and `ksproxy` in it runs with a `PATH` without `node`, in a made-up home, with a made-up ssh target whose `ssh` is `test/fixtures/fake-ssh.js`. So no real `sshd` is tried.
- Node's documents say a program file on macOS x64 (Intel) is not supported. It is built and tried there all the same.
- macOS: the file is signed ad hoc (`codesign --sign -`), as macOS runs no program without a signature. It is not notarized: that needs a paid account of Apple. A file that a browser downloaded is therefore stopped by macOS; one that `curl` downloaded is not.

### release.yml

- Triggers only on tags matching `v*`.
- The job holds `contents: write` (to create the GitHub release) and `id-token: write` (so npm can exchange the workflow's OIDC identity for a short-lived publish credential; this is what Trusted Publishing and provenance need).
- Trusted Publishing needs a recent npm, so the job installs `npm@latest` before publishing.
- The tag must equal `v` plus the `package.json` version, so a mistyped tag cannot publish the wrong version.
- The job `binaries` (`binaries.yml`) builds and tries the four program files first; `publish` needs it. A platform that fails therefore stops the release before npm or GitHub has anything.
- `SHA256SUMS` names each of the four files, so a file that did not arrive stops the job before the publish.
- The files and `SHA256SUMS` go up with the GitHub release. When the release exists already, as after a run that stopped half way, `gh release upload --clobber` puts them there again; a new build does not give the same bytes, so all five are replaced together. `gh release create` with files makes a draft, uploads, then publishes: `gh release edit --draft=false` publishes a draft that a run left behind (a cancelled job or a lost runner). Do not use "Re-run all jobs" on a release that is complete: it builds other bytes and replaces public files one by one. "Re-run failed jobs" keeps the files of the first build.
- Tests run before publishing. `npm publish --provenance --access public` attaches a provenance statement linking the package to this workflow run.
- `gh release create` uses `GH_TOKEN` from `github.token`, with `--verify-tag` and generated notes.

### pages.yml

- Triggers on push to `main` that touches `site/**` or the workflow itself, and by hand with `workflow_dispatch`.
- Before the deploy it runs `test/install-script.test.js`: the site serves `install.sh`, and `ci.yml` does not run for a change under `site/` alone.
- Permissions are `pages: write` and `id-token: write` (both required by `deploy-pages`) plus `contents: read`.
- The concurrency group `pages` does not cancel a deployment in progress, so a half-finished deploy is never interrupted.
- The `github-pages` environment carries the deployed URL, shown on the workflow run.

### e2e.yml

- Starts by hand only (`workflow_dispatch`): a run builds Docker images and downloads packages, which costs more Actions minutes than `ci.yml`.
- One job on `ubuntu-24.04`, which has Docker with the compose plugin: it checks out and runs `scripts/e2e.sh`. Node runs inside the containers, so a run without the input `program` has no `setup-node` step. The newer `ubuntu-latest` image has Docker 29.4, which leaves out a layer that another image already unpacked, so `docker save` of the k3s images fails (https://github.com/moby/moby/issues/49784, fixed in Docker 29.9.0). Go back to `ubuntu-latest` when the runner has Docker 29.9 or later (https://github.com/actions/runner-images/issues/15330).
- With the input `program` (off by default) the job first builds the Linux program file, as `binaries.yml` does, and `E2E_PROGRAM` puts it in the runner in place of `node bin/ksproxy.js`: the same checks then try the file that a release holds, also the parts it starts itself (`ksproxy mcp`, the web page, `ssh-askpass`).
- With the input `rust` (off by default, and before `program` when both are set) the job builds the program of `rust/` for `x86_64-unknown-linux-musl` with `musl-tools` and runs the checks with it: it is static, so it also starts in the runner of the tests, whose glibc is older than that of the machine that builds it.
- When the run fails, a last step prints the logs that `scripts/e2e.sh` saved in `e2e/logs/`. Every secret in them was made for that run only.
- Those logs hold output of third-party code (the MCP server from npm, PostgreSQL), so workflow commands are paused with `::stop-commands::` and a random token while they are printed: a line in a log cannot set an output, a mask or a file.

### rust.yml

The checks of the Rust version (`rust/`), while it is built beside the Node version.

- Starts on a push to the branch `rust-mac-check` (see below) and on a push to the branch `rust`: once a whole group of parts (a branch `rust-node-*`) is merged there. The parts, and their merges into a group, are tested in their own containers, so they use no runner. It can be started by hand too (`workflow_dispatch`), which GitHub offers only for a workflow whose file is on the default branch.
- On Linux: `cargo fmt --check`, `cargo clippy` with warnings as errors, and `cargo test --workspace`.
- On macOS the same but the format. It runs only on a push to `rust-mac-check`, or when the workflow is started by hand with `mac` on (the owner, 24 December: the Mac job runs before a release only). A start by hand needs the file on the default branch, so until then a push of that branch is the way; until then the run in the folders of a Mac (`rust/mac-tmp.sh`) is part of the local checks. It runs on `macos-15-intel`: the Apple silicon machines are short, and four runs in a row got none. The program files are still built and tried on both.
- `rustup toolchain install` installs the version, `clippy` and `rustfmt` that `rust/rust-toolchain.toml` names. No action of another publisher is used for it.
- `--locked`: a build that would change `rust/Cargo.lock` fails.
- `--no-fail-fast`: a failure in one crate does not hide those of the others, so one run on a Mac tells all.
- No debug information and no files for a next build (`CARGO_PROFILE_DEV_DEBUG`, `CARGO_INCREMENTAL`): the runner builds once, and a failed test still names its file and line. The Mac has 90 minutes, as its tests alone took 34 when they were half as many.
- On Linux also `cargo deny check` against `rust/deny.toml` (licences, advisories, crates.io as the only source). `cargo install` builds that one version of `cargo-deny` on the runner, a few minutes; no action of another publisher is used. So a new advisory can fail a run whose code did not change.
- No coverage gate yet: it needs a package that is not installed.
