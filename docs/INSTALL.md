# Install ksproxy

How to install ksproxy, which is one program, and how to update and remove it.

**Contents**

- [The program file](#the-program-file)
- [What you need](#what-you-need)
- [Update and remove](#update-and-remove)
- [With npm](#with-npm)
- [From a checkout](#from-a-checkout)
- [If it does not run](#if-it-does-not-run)

## The program file

```
curl -fsSL https://ksproxy.github.io/cli/install.sh | sh
```

- **One program.** `ksproxy` needs no Node.js and no other runtime. On Linux x86_64 it is about 35 MB, about 12 MB to download.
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
| macOS | Apple silicon or Intel |
| Linux | x86_64 or arm64, any distribution, Alpine too. No system library |
| Windows | not possible: run the line inside WSL |

- **Both ways** need `ssh`, and the client of a kind that you use, such as `kubectl` or `psql`.
- **The web page on Linux** (`start --view`) needs kernel 5.13 or later with Landlock. Without it `start` says `the page process ended` and works as usual.
- **A browser download** is stopped by macOS, as the file is not notarized. The `curl` line is not stopped.

**On Linux, what may differ** from other programs of your system, as the program is linked with musl:

- **Two name servers that disagree** (split DNS, a VPN): ksproxy takes the fastest answer, not the one of the first server listed.
- **A name with very many addresses:** fewer are given, such as 48 of 60.
- **`TZ=EST5EDT`, `CST6CDT`, `MST7MDT` or `PST8PDT`:** times are one hour ahead in winter. Use a name such as `America/New_York`.
- **A user from a directory service** (LDAP, SSSD): set `HOME`, or ksproxy finds no home folder.

## Update and remove

- **Update:** run the install line again, then stop `ksproxy start` and start it again.
- **Remove:** delete `~/.local/bin/ksproxy`. Your inventory and `~/.ksproxy` stay.
- **Your own folder:** if you set `KSPROXY_INSTALL_DIR`, set it again for an update, and delete the file there.

> [!TIP]
> Moving from npm? First run `npm uninstall -g @ksproxy/cli`, then the install line. Then connect your agent again: `claude mcp remove ksproxy`, then the line that `ksproxy mcp-template claude` prints.

## With npm

```
npm install -g @ksproxy/cli
```

- **The same program.** npm installs `@ksproxy/cli` and, with it, the one package that holds the program for your system, such as `@ksproxy/cli-linux-x64`.
- **Do not leave optional packages out** (`--omit=optional`). The program is in one of them.
- **Node.js** is used by npm and to start the program. ksproxy itself does not run in it.
- **An older agent line** (`node --disable-sigusr1 PATH/bin/ksproxy.js mcp`) goes on working.

## From a checkout

You need Rust ([rustup](https://rustup.rs) takes the version that `rust/rust-toolchain.toml` names) and a C compiler.

```
git clone https://github.com/ksproxy/cli.git ksproxy
cd ksproxy/rust
cargo build --release --locked -p ksproxy
```

The program is `rust/target/release/ksproxy`.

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
| `does not match SHA256SUMS` | run the line again; nothing was changed |
| `the program file for PLATFORM is missing` (npm) | run `npm install -g @ksproxy/cli` without `--omit=optional`, or use the install line |
