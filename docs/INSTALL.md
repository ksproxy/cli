# Install ksproxy

How to install ksproxy as one program file without Node.js, or with npm, and how to update and remove it.

**Contents**

- [The program file](#the-program-file)
- [What you need](#what-you-need)
- [Update and remove](#update-and-remove)
- [With npm](#with-npm)
- [If it does not run](#if-it-does-not-run)

## The program file

```
curl -fsSL https://ksproxy.github.io/cli/install.sh | sh
```

- **One file.** `ksproxy` holds its own Node.js (26.15.1) and needs no other. It is about 125 to 155 MB.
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
| Linux | glibc 2.28 or later, x86_64 or arm64, and the library `libatomic.so.1` |
| Alpine and other musl Linux | not possible: use npm |
| Windows | not possible: run the line inside WSL |

- **Both ways** need `ssh`, and the client of a kind that you use, such as `kubectl` or `psql`.
- **Intel Macs:** Node.js says a program file is not supported there. ksproxy tries each release's file on an Intel Mac.
- **A browser download** is stopped by macOS, as the file is not notarized. The `curl` line is not stopped.

## Update and remove

- **Update:** run the install line again, then stop `ksproxy start` and start it again.
- **Remove:** delete `~/.local/bin/ksproxy`. Your inventory and `~/.ksproxy` stay.
- **Node.js fixes** reach the program file only with a new ksproxy release.

> [!TIP]
> After a move from npm, connect your agent again: `ksproxy mcp-template claude` prints a new line with the path of the program.

## With npm

```
npm install -g @ksproxy/cli
```

- **You need:** Node.js 24 or later, on macOS or Linux. No npm dependencies.
- **From a checkout:** `git clone https://github.com/ksproxy/cli.git ksproxy`, `cd ksproxy`, `npm link`.

## If it does not run

| Text | What to do |
|---|---|
| `has no program files for download` | the version is older than 0.25.0, or does not exist |
| `the system library libatomic.so.1 is missing` | on Debian or Ubuntu: `apt-get install libatomic1` |
| `does not match SHA256SUMS` | run the line again; nothing was changed |
