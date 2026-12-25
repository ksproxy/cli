# Install ksproxy

How to install ksproxy as one program file without Node.js, or with npm, and how to update and remove it.

**Contents**

- [The program file](#the-program-file)
- [What you need](#what-you-need)
- [Update and remove](#update-and-remove)
- [The font of the icons](#the-font-of-the-icons)
- [With npm](#with-npm)
- [An alpha of the Rust version](#an-alpha-of-the-rust-version)
- [If it does not run](#if-it-does-not-run)

## The program file

```
curl -fsSL https://ksproxy.github.io/cli/install.sh | sh
```

- **One file.** `ksproxy` holds its own Node.js (26.15.1) and needs no other. It is about 150 to 160 MB, and about 45 to 50 MB to download. Program files start with version 0.25.0.
- **What the line does.** It finds your system and processor, downloads the file of the newest release from GitHub, checks it against `SHA256SUMS`, and puts `ksproxy` in `~/.local/bin`.
- **Another version or folder.** Set `KSPROXY_VERSION` or `KSPROXY_INSTALL_DIR` for `sh`, after the pipe:

  ```
  curl -fsSL https://ksproxy.github.io/cli/install.sh | KSPROXY_VERSION=0.25.0 sh
  ```

- **`PATH`.** If the folder is not in your `PATH`, the script prints the line to add. It changes no shell file.
- **By hand.** Each release at https://github.com/ksproxy/cli/releases has `ksproxy-PLATFORM.tar.gz` for `darwin-arm64`, `darwin-x64`, `linux-x64` and `linux-arm64`, and `SHA256SUMS`. Versions before 0.25.0 have none.

> [!WARNING]
> `SHA256SUMS` comes from the same release as the file. It finds a broken download, not a release that someone replaced.

## What you need

| System | Needs |
|---|---|
| macOS | 13.5 or later, Apple silicon or Intel |
| Linux | glibc 2.28 or later, x86_64 or arm64, and the libraries `libatomic.so.1`, `libstdc++.so.6` and `libgcc_s.so.1` |
| Alpine and other musl Linux | not possible: use npm, with GNU coreutils (`apk add coreutils`) |
| Windows | not possible: run the line inside WSL |

- **Both ways** need `ssh`, and the client of a kind that you use, such as `kubectl` or `psql`.
- **Intel Macs:** Node.js says a program file is not supported there. ksproxy tries each release's file on an Intel Mac.
- **A browser download** is stopped by macOS, as the file is not notarized. The `curl` line is not stopped.

## Update and remove

- **Update:** run the install line again, then stop `ksproxy start` and start it again.
- **Remove:** delete `~/.local/bin/ksproxy`. Your inventory and `~/.ksproxy` stay, and so does the [font of the icons](#the-font-of-the-icons), which you remove as [the icons](START-INTERACTIVE.md#the-icons) says.
- **Your own folder:** if you set `KSPROXY_INSTALL_DIR`, set it again for an update, and delete the file there.
- **Node.js fixes** reach the program file only with a new ksproxy release.

> [!TIP]
> Moving from npm? First run `npm uninstall -g @ksproxy/cli`, then the install line. Then connect your agent again: `claude mcp remove ksproxy`, then the line that `ksproxy mcp-template claude` prints. For another agent program, see [AGENTS.md](AGENTS.md).

## The font of the icons

`ksproxy start --interactive` copies one font, `ksproxy-icons.ttf`, into your fonts folder. [The icons](START-INTERACTIVE.md#the-icons) says where, and how to remove it.

```
ksproxy start --all --interactive
```

## With npm

```
npm install -g @ksproxy/cli
```

- **You need:** Node.js 24 or later, on macOS or Linux. No npm dependencies. A regex rule with `(?i:` needs [Node.js 26](RULES.md#regex-rules).
- **From a checkout:** `git clone https://github.com/ksproxy/cli.git ksproxy`, `cd ksproxy`, `npm link`.

## An alpha of the Rust version

ksproxy in Rust is tried as an alpha beside the Node version. A normal install still gives the Node version.

```
npm install -g @ksproxy/cli@alpha
```

- **You need:** Node.js 24 or later, on macOS or Linux, x86_64 or arm64. npm also installs the package that holds the program for your system.
- **Your agent:** the line it has, with `bin/ksproxy.js`, goes on working. Node only starts the program, then ksproxy runs without it.
- **Without Node.js:** give `install.sh` the version, as above: `KSPROXY_VERSION=X.Y.Z-alpha.N`.
- **The program file of the alpha** is built for macOS 11.0 (Apple silicon) and 10.12 (Intel) or later, and for Linux as a static program, which needs no system library and is meant to run on Alpine too. These older systems were not tried.
- **Linux before 5.13:** `ksproxy start --view` has no web page. The rest works.
- **Back to the Node version:** `npm install -g @ksproxy/cli@latest`. If you connected an agent again during the alpha, connect it once more.

| Text | What to do |
|---|---|
| `the program file for PLATFORM is missing` | run `npm install -g @ksproxy/cli@alpha` without `--omit=optional`, or use `install.sh` |

## If it does not run

| Text | What to do |
|---|---|
| `has no program files for download` | the version is older than 0.25.0, or does not exist |
| `the system library libatomic.so.1 is missing` | on Debian or Ubuntu: `apt-get install libatomic1` |
| `does not match SHA256SUMS` | run the line again; nothing was changed |
