# Trial 0c: the lock of the web page, and TLS

- **The lock: it works on Linux and on macOS 15,** and forbids more than Node's switch does. Two things need a decision: on Linux it loses `inventory.json` when an editor replaces the file, and on macOS it stands on a function that Apple calls deprecated.
- **TLS: `rustls` reaches every server of `e2e/` that ksproxy speaks TLS to.** It does not reach TLS 1.2 servers that offer only old ciphers (CBC, RSA key exchange, DHE), which Node 26.15.1 still does. That needs a decision.

Asked: step 0c of the plan to move ksproxy to Rust. Done on 2026-12-22 with Rust 1.97.0 here and 1.100.1 on GitHub, against Node 26.15.1, the version inside the program files of 0.25.0.

## What was run

| What | Where | Command, in `page/` or `tls/` |
| --- | --- | --- |
| The lock | container, kernel 6.18 (Landlock 7), as root | `cargo build --release && node check.mjs target/release/page` |
| The lock | GitHub, `ubuntu-24.04`, kernel 7.0 (Landlock 8), normal user | the same, static program |
| The lock in Docker 28 | GitHub, image `node:24`, as root and as `node`, Docker's usual limits | the same |
| The lock | GitHub, `macos-15` (15.8.3, Apple silicon), normal user | the same |
| TLS, 100 made-up servers | container and GitHub, `openssl s_server` 3.0.13 | `node cases.mjs target/release/tls` |
| CA list, files of a listener, decoders | container and GitHub | `node more.mjs target/release/tls` |
| TLS to the servers of `e2e/` | GitHub, images of `scripts/e2e.sh` | `./servers.sh target/release/tls` |

Runs on GitHub (workflow `rust-lock`):

| Run | Commit | What it gave |
| --- | --- | --- |
| 51079874947 | `141b82f` | The lock: Linux, Docker and **macOS** passed |
| 51081060701 | `9436c40` | The lock on Linux with the run without a lock, and the made-up TLS servers: passed. The `e2e` servers did not start (a mistake in `servers.sh`, fixed). No Apple silicon machine was free |
| 51084567498 | `01b8579` | All Linux jobs passed, with the `e2e` servers |
| 51085545895 | `566b278` | The same. Again no Apple silicon machine was free, so the run is marked as failed |

## Part 1: the lock

### What today's lock is

From `src/web/process.js`, `main.js`, `page-process.js` and `data.js`:

- **May read:** `src/` and `package.json` of ksproxy (not in a program file), `inventory.json` and `projects/` of the configuration folder, and `session/`, `logs/`, `p/` and `listen/` of the state folder. A folder made later counts too.
- **May not:** read anything else, write, start a program, load native code, or start a worker thread.
- **The network is open:** where Node has `--allow-net`, the page gets it, since it must listen.
- **It needs two more things:** to ask whether a process lives (signal 0), and to connect to the control socket of another start (`s/`, `p/NAME/s/`).
- **Limits:** 64 MB of heap, priority 10, five variables, standard error thrown away. It ends when standard input ends.
- **No switch, no page.** The same when a folder name holds a comma or a star, or when the secret store would be readable.

### What the Rust page does

It listens first, then locks itself, then reads. The lock holds for the whole process and cannot be taken back.

- **Linux:** the crate `landlock` for files, network and signals, and `seccompiler` for system calls: no new process, no new program, nothing opened for writing, no socket but one of this machine's files.
- **macOS:** `sandbox_init` with a profile of our own that begins with `(deny default)`. No crate is needed.
- **Memory:** a counter in the allocator ends the program above 64 MB. It works the same on both systems.

### Tries from inside the locked program

"Yes" means that it could be done. A run without the lock showed that each forbidden try works there, on Linux. On macOS that run is missing.

| Try | Node | Rust, Linux | Rust, macOS 15 | Rust is |
| --- | --- | --- | --- | --- |
| Serve the page, read the named folders, also after a log rotation | yes | yes | yes | equal |
| Read the log of a project made later | yes | yes | yes | equal |
| **Read `inventory.json` after an editor replaced it** | yes | **no** | yes | **broken on Linux, question 1** |
| **Read `projects/` when it is made after the lock** | yes | **no** | yes | **broken on Linux, question 1** |
| Ask a control socket; see whether a process lives | yes | yes | yes | equal |
| Read a file outside, the secret store, `/etc/passwd`, the variables of `start` | no | no | no | equal |
| Read the store through a link inside `logs/` | yes | no | no | stronger |
| See that a file outside exists, and its size | no | **yes** | no | weaker on Linux |
| Make, change, empty, rename or remove a file, change its mode | no | no | no | equal |
| Start a program or a process | no | no | no | equal |
| Connect to another port, listen on a new one, send UDP | yes | no | no | stronger |
| Connect to a socket file outside `s/` | yes | yes, before kernel 7.1 | no | equal or stronger |
| Send a real signal to another process | yes | no | no | stronger |
| Take 200 MB of heap | ends | ends | ends | equal |
| Memory at the start | 65 MB | 1 to 3 MB | 5 MB | smaller |

### Where it works

| System | Result |
| --- | --- |
| Linux 5.13 or later, with Landlock switched on | Works. With only what 5.13 knows (tried by asking for no more), the table above stays the same, because seccomp covers the rest |
| Linux before 5.13, or Landlock switched off | The page does not start, and says why (tried by making the call answer "not there"). Ubuntu 20.04 (5.4) and Debian 11 (5.10) are such systems |
| Docker | Works with Docker 28's usual limits, as root and as a normal user. A container uses the kernel of its host. An old Docker or a strict profile may refuse the calls; then the page does not start |
| WSL2 | Should work, **not tried**. Microsoft's kernel files for 5.15, 6.6 and 6.18 have `CONFIG_SECURITY_LANDLOCK=y`, `landlock` first in `CONFIG_LSM`, and `CONFIG_SECCOMP_FILTER=y` ([6.6](https://raw.githubusercontent.com/microsoft/WSL2-Linux-Kernel/linux-msft-wsl-6.6.y/arch/x86/configs/config-wsl)) |
| macOS 15 | Works, on the first try |
| macOS 26 and 27 | **Not tried**, see below |

**Apple calls it deprecated.** The manual pages on macOS 15 say `DEPRECATED` for `sandbox_init` and for `sandbox-exec`, and name the App Sandbox instead, which is for signed apps. The language of the profile was never documented. In the SDK of macOS 27 Apple removed its ready-made profiles ([memcached](https://github.com/memcached/memcached/issues/1313)); a program that uses one is killed on 27.2, while a profile of its own, as we use, still worked on 27.0 and 27.2 ([one project's report](https://github.com/Layr-Labs/d-inference/pull/2945)). So it works today, without a promise.

## Part 2: TLS

ksproxy itself speaks TLS for `http`, `elasticsearch`, `rabbitmq`, remote `mcp` and `redis`, and as the listener with `--tls-cert`. The database, Kafka and Kubernetes clients bring their own TLS, so nothing changes there. ksproxy has no client certificates.

### The servers of e2e

| Server | Node 26.15.1 | `rustls` with `ring` | `rustls` with `aws-lc-rs` |
| --- | --- | --- | --- |
| Redis (`cache:6380`) | TLS 1.3, reply | same | same |
| RabbitMQ 3.10.5 (`mq:15671`) | TLS 1.3, reply | reply, then "unexpected end of file" | the same as `ring` |
| The Grafana stand-in (`grafana:443`) | TLS 1.3, reply | same | same |
| The remote MCP server (`mcp-remote:8443`) | TLS 1.3, reply | same | same |
| Elasticsearch 8.19 (`es:9200`) | TLS 1.3, reply | same | same |
| Kafka 4.4 (`kafka:9093`), handshake only | TLS 1.3 | same | same |

Each refused a wrong name and a missing CA. **RabbitMQ closes without the TLS goodbye:** the text is whole, but `rustls` calls the end an error, and Node does not (see "Three more things").

PostgreSQL and MariaDB (TLS after a first plain message, through `psql` and `mariadb`) and k3s (through `kubectl`) were not tried: ksproxy never speaks TLS to them.

### The crypto part: `aws-lc-rs`

| | `ring` 0.17.14 | `aws-lc-rs` 1.20.0 |
| --- | --- | --- |
| Newest release | 2025-03 | 2026-12 |
| Published by | one person | a team at Amazon |
| Licence | Apache-2.0 and ISC | ISC, Apache-2.0, MIT, BSD-3-Clause |
| Known holes in this version | none | none |
| P-521 certificates; post-quantum key exchange, as Node has | no; no | yes; yes |
| State in `rustls` 0.23 | marked deprecated since 0.23.48 | the default |
| Build needs | C compiler | C compiler, no CMake |
| Static Linux (musl) | built here with plain `gcc` | **needs `musl-gcc`**, which `ubuntu-24.04` on GitHub does not have; plain `gcc` fails |
| Size of the trial program; first build here | 2.5 MB; 20 s | 4.6 MB; 32 s |

Proposal: `aws-lc-rs`. `ring` is the way back if the musl build makes trouble. Built: Linux x64 (both), static Linux x64 (`ring`).

### Where rustls differs from Node 26.15.1

What Node allows was read from Node itself: TLS 1.2 and 1.3; a cipher list that ends in `HIGH`; key exchange `auto`.

**Node connects, `rustls` does not:**

| Case | Who has it |
| --- | --- |
| **TLS 1.2 with only CBC ciphers** (ECDHE with AES-CBC) | Older Windows, Java and appliance servers. The most likely one |
| **TLS 1.2 with RSA key exchange or DHE only** | The same, older |
| No `subjectAltName`, only a CN that fits | Old certificates made by hand |
| **A certificate that signed itself and says "I am a CA"**, given in `extraCaFiles` | Common: `openssl req -x509` makes these. **Solved** in `tls/src/own.rs`: 69 lines, no package |
| Certificates of version 1 | Very old ones made by hand |
| Certificates with an RSA-PSS or Ed448 key, or signed with SHA-224 or RSA-PSS; an RSA key of 2,047 bits; a name such as `w*.example.com` | Rare |
| Key exchange P-521, X448 or ffdhe2048 only; ciphers CCM and ARIA | Rare |

**`rustls` connects, Node does not** (it checks less of a CA that you named):

- the CA has expired
- the certificate named as CA says that it is none, or does not say it
- only the intermediate is named, not the root

**The same in both:** TLS 1.0 and 1.1 are refused; RSA 1024, SHA-1 and MD5 signatures are refused; a CA that is itself signed with SHA-1 works; RSA 2048 to 8192, P-256, P-384, P-521 and Ed25519 work; IPv4 and IPv6 addresses need an IP entry in the certificate; `*.example.com`, short names and underscores work; expired, wrong-name and unknown-CA certificates are refused, each with an error that fits today's texts; a server that asks for a client certificate but does not insist works.

**Three more things that the port must do:**

- **The end of a reply.** A server that closes without the TLS goodbye, as RabbitMQ of `e2e/` does, is an error in `rustls`. Node takes it as the end. The `http` engine must do so too.
- **The CA list.** Node has 118 CAs, `webpki-roots` 1.0.12 has 112. Missing: DigiCert Trusted Root G4, QuoVadis Root CA 1 G3 and 3 G3, Buypass Class 2 and Class 3, Certigna Root CA. The reason was not found.
- **The CAs of the system.** ksproxy puts them into the file for `psql` and `mysql`, and Node's switch `--use-system-ca` adds them. In Rust that needs a package: `rustls-native-certs` 0.8.5 (by the `rustls` team, 2026-10, Apache-2.0, ISC or MIT). Not tried. `NODE_OPTIONS` such as `--tls-min-v1.0` stop working.

**The listener** (`--tls-cert`, `--tls-key`) takes the same key files as Node with `aws-lc-rs`: RSA 2048 to 8192, P-256, P-384, P-521, Ed25519, in all three PEM forms. The error texts differ.

### Decoders for `br` and `zstd`

| | `brotli-decompressor` 6.4.2 | `ruzstd` 0.9.1 |
| --- | --- | --- |
| Newest release | 2026-12-04 | 2026-10-11 |
| Published by | one person, in Dropbox's repository | one person |
| Licence | BSD-3-Clause or MIT | MIT |
| Known holes | none recorded | 2, fixed in 0.7.3 and 0.9.1. Never use an older one |
| C compiler | no, plain Rust | no, plain Rust |

Looked at and not proposed: `brotli` (the same decoder plus a packer that we do not need), `brotlic` (C), `zstd` 0.14.5 (C, and 16 advisories for it, `zstd-safe` and `zstd-sys` in 2026, all fixed). Advisories: the RustSec `advisory-db` of 2026-12-22.

Compared with the decoders of `src/kinds/engines/http.js`, together with `flate2`, on 44 inputs:

- **Same text** for whole replies, and same stop at the limit with 1 GB of zeros packed small.
- **Replies that stop too early:** the simple readers of `flate2` and `brotli-decompressor` give an error, Node gives the text. `tls/src/decode.rs` shows the way that does as Node.
- **Still different,** all on broken replies: a broken `gzip`, `deflate` or `zstd` reply gives an error in both, but more or less text before it; extra bytes after a `gzip` reply are an error in Node only. A `zstd` reply that is cut gives no text in Rust.
- ksproxy never asks a server for `zstd`, so it comes only from a server that sends it unasked.

## Questions for the owner

1. **Linux: may the page read the whole configuration folder, in place of `inventory.json` and `projects/` only?** Landlock knows files, not names: when an editor or ksproxy writes a new `inventory.json`, the page loses it until the next start. Proposal: yes (tried, both broken lines of the table then work). The page could then read other files that you keep in that folder. The other way: `start` reads the inventory and sends it to the page. That keeps today's limit and is more work. Either way `start` makes missing folders before the page starts.
2. **An inventory or project file that is a link to another folder (dotfiles)?** Node follows every link. The lock allows a link only when its target is named. Proposal: `start` names the targets of the links that exist when it starts; a link made later is not read.
3. **An old kernel or a system without Landlock?** Proposal: as today, no lock means no page, with a clear line. Everything else of `start` works.
4. **macOS: is a deprecated function good enough?** Proposal: yes, there is no other one for a program like ours. When Apple takes it away, the page does not start and says so. Please run `cargo build --release && node check.mjs target/release/page` in `rust/trials/lock/page` on your Mac, above all if it has macOS 26 or 27.
5. **Do you have a server with only old TLS 1.2 ciphers?** To see it, run this for a server; "handshake failure" from both lines means that Rust would not reach it:

   ```bash
   openssl s_client -connect web1.example.com:443 -tls1_3 </dev/null
   openssl s_client -connect web1.example.com:443 -tls1_2 -cipher 'ECDHE+AESGCM:ECDHE+CHACHA20' </dev/null
   ```

   Proposal: stay with `rustls`, and say in the error that the server offers only old ciphers. If you have such servers, the way out is OpenSSL inside the program (crate `openssl`), which should behave as Node does; it was not tried, and it is C code that we would have to update.
6. **Certificates with only a CN, or of version 1?** Proposal: refuse them with a clear text and list them in `DIFFERENCES.md`.
7. **An expired CA in `extraCaFiles`?** Proposal: do as Node: do not trust it. ksproxy reads its end date already.
8. **The six missing CAs?** Proposal: take `webpki-roots` as it is; `extraCaFiles` helps in the rare case.
9. **Packages for gate 0:** `landlock`, `seccompiler` (its last release is of 2025-03; made for Firecracker-like programs, few changes), `rustls` with `aws-lc-rs`, `brotli-decompressor`, `ruzstd`, `rustls-native-certs`. The build of static Linux files needs `musl-gcc`.

## Not checked

- On macOS, what was added after the first run: the tries without the lock, a direct `exec`, the control sockets of projects (`p/`) in the profile, and the build of the TLS client. GitHub had no Apple silicon machine for it, twice. "Start a program" was refused there with "No such file or directory", which the lock may not be the reason for; starting a process (fork) was refused by the lock.
- macOS 26 and 27, Intel Macs, WSL2, a real kernel older than 6.18, a kernel of 7.1 or later.
- Linux on arm64: the locked page was built for it, not run.
- `aws-lc-rs` in a static Linux program: no `musl-gcc` here or on the GitHub machine.
- The lock with `hyper` and `jiff`. The trial used `tokio`. A time zone file must be read before the lock.
- How `NODE_EXTRA_CA_CERTS` itself is read. The CA went into the default list, as `src/trust.js` does it.
- A real old server. The old ciphers were tried with `openssl s_server`.
