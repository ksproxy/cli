# 10. ksproxy in Rust

> **NOT DONE YET.** Written 2026-12-22. The owner said the same day: "Push plan, start step 0". Only step 0 is in work. Each later step begins only when he says to start it.

Read `HANDOFF-CLOUD.md` first; its sections 3 and 4 bind here. The owner asked for this plan on 2026-12-22, after 0.25.0 ("let help me to plan to fully move the tools to rust"). It replaces the older words "Stay with Node" (`HANDOFF-CLOUD.md`, section 6) and "no rewrite in another language" (plans 7 and 9) from the moment he starts it.

**Goal:** `ksproxy` is one Rust program that does what 0.25.0 does, reads the same files, and gives the same answers. `npm install -g @ksproxy/cli` and `npx @ksproxy/cli` go on working.

**The owner's words that bind this plan:**

- "I expect to run it parallel then merge between nodes and leaves."
- "make sure the npx and npm still able to install."
- "I also want to make sure we can spinup many cloud sessions to run build the app in rust parallel."
- Older ones that stay: use the client programs; every client program also from a path the user gives; check that a package is maintained before choosing it; no safety rule he did not ask for.

**How it is built:** one trunk that everything needs, then 15 leaves in two waves. Each leaf is one nested cloud session on its own branch and in its own folder. Leaves merge into 3 nodes, nodes into the root branch `rust`. The Node version answers every question of the kind "what is right?": its own tests record what each function gets and gives, and Rust must give the same.

**Models:** Sonnet for every leaf and node. Opus for all reviews, and for four pieces, because an error there opens a connection or shows a secret: the rule check (in the trunk), `ssh`, `secrets`, `wire`. Never Fable.

## 1. What was tried before this plan was written

| Question | Result, 2026-12-22 |
| --- | --- |
| Can many cloud sessions build Rust at once? | Yes. 11 nested sessions were started within 27 seconds and built at the same time. All 11 passed. Each has 4 processors, 15 GB and Rust 1.97.0 |
| How long is a first build? | 16 to 22 seconds (test build), 23 to 32 seconds (release build), with all packages of section 5 that are large |
| Docker in a session? | No. The end-to-end tests run on GitHub (workflow `e2e`) |
| Can the tests of the Node version check Rust? | Not as they are: 281 of 345 test files only import JavaScript. But their calls can be recorded: a run of the whole suite gave 75,314 answers that can be repeated (4.6 MB packed), for 551 of the 897 exported functions. The suite went through as without the recording (the same 8 known failures of the container). Two small functions ported to Rust passed against them, and a wrong port was caught |
| npm and `npx` with a program file? | Yes, on Linux: a small package plus one package per platform, also with install scripts off, and with an old agent line that names `bin/ksproxy.js` |
| Do `regex(...)` rules mean the same in Rust? | So far yes. `regress` against Node, on every pattern of the recorded calls that is not marked slow and every text: 2,203 patterns, 679 texts, 1,494,479 comparisons, **0 differences**. 2 patterns that Node takes were refused, each with groups nested very deep. `regress` has no time limit, and ksproxy needs one (100 ms) |

## 2. The tree

Numbers are lines of JavaScript in 0.25.0. The page in the browser (`src/web/page/`, 4,100 lines) stays JavaScript and goes into the program as it is.

```text
rust                              root: whole program, e2e, the owner's Mac test
└─ trunk                   7,130  first, alone
   ├─ node-kinds                  wave 1
   │  ├─ ssh               2,650
   │  ├─ kube              3,090
   │  ├─ http              1,270
   │  ├─ sql               2,790
   │  ├─ data              2,860
   │  ├─ mcpkind           4,360
   │  └─ local               820
   ├─ node-session                wave 1
   │  ├─ secrets           2,240
   │  ├─ inventory         1,880
   │  ├─ wire              2,300
   │  └─ agent             1,960
   └─ node-app                    wave 2, on node-kinds and node-session
      ├─ start             3,980
      ├─ commands          3,500
      ├─ screen            1,280
      └─ web               3,080
```

Every file of `src/` belongs to exactly one part:

| Part | Folder in `rust/crates/` | Files of `src/` |
| --- | --- | --- |
| trunk | `base` | allowlist, audit, block, checks, exec, json-place, opening-line, paths, rules-id, self, server-change, session, spans, text, trust; `kinds/command/block-words.js`; `kinds/engines/`: command, connection-string, doctor, file-roots, http, resp, string-target; `kinds/local/folder.js`; `kinds/shared.js` |
| ssh | `ssh` | `kinds/engines/tunnel.js`; `kinds/ssh/`: askpass, connection-words, index, init, login-texts, master, password-login; ssh-askpass |
| kube | `kube` | `kinds/engines/pod-stream.js`; `kinds/kubernetes/`: cluster, forward, index, routes |
| http | `http` | `kinds/elasticsearch/index.js`; `kinds/engines/`: http-block, http-service; `kinds/http/`: index, reach; `kinds/rabbitmq/index.js` |
| sql | `sql` | `kinds/engines/`: sql-connection, sql-service, sql; `kinds/mysql/index.js`; `kinds/postgres/index.js`; `kinds/sqlite/index.js` |
| data | `data` | `kinds/command/index.js`; `kinds/kafka/index.js`; `kinds/mongodb/`: document, index, script; `kinds/redis/`: connection, index, words |
| mcpkind | `mcpkind` | `kinds/engines/mcp-client.js`; `kinds/mcp/`: activity, answer, browser-login, discover, export, index, login, oauth-client, oauth-http, pin, rules |
| local | `local` | `kinds/local/`: index, scope |
| secrets | `secrets` | credentials, keychain, secret-command, secret-file, secret-sources, terminal, vault-access, vault |
| inventory | `inventory` | doctor-folder, inventory-access, inventory, portforward, projects, raw-inventory, select |
| wire | `wire` | broker, control, listen-status, listen, log-follow, log-format, log-read, review, token |
| agent | `agent` | agent-md, all-projects, mcp-all, mcp, session-tools, tools |
| start | `start` | reconnect-cli, start-live, start-many, start-table, start |
| commands | `commands` | cli, doctor, owner-ports, portforward-cli, rule-tester, rules-history, secrets-cli, validate |
| screen | `screen` | `start-screen/`: boxes, index, keys, places, state, term, view |
| web | `web` | `web/`: data, fields, lines, main, page-process, process, project-lines, read, server, state, tally, tester-route |
| root | `ksproxy` | entry; `kinds/index.js` |

**Layout.** `rust/Cargo.toml` is the workspace, `rust/Cargo.lock` is committed. Each folder of the table is one crate named `ksp-<folder>` (`ksp-base`, `ksp-ssh`), because a public package is called `http` too; the program is `ksproxy`. In code this plan writes `base::` for `ksp_base::`. The crate of a leaf depends on `ksp-base` only, never on another leaf, so leaves build and test alone. `ksproxy` puts them together. In wave 2 the four crates may also depend on those of wave 1.

## 3. What the parts share

The leaves of wave 1 need each other in a few places today (found from the imports). The trunk removes each one before wave 1 begins:

- **Small functions move into `base`:** `isSecretRef`, `secretNameOf`, `credentialRefs`, `isPlainUser`, `notSetName`, `readFileOfStore`, `resolveProgram`, `checkProgram`, `LOADER_PREFIXES`, `checkTunnel`, `checkTo`, `knownHostsFiles`, `checkSshOptions`, `SSH_CONNECTION_KEYS`, `sshConnection`, `checkPasswordEnv`, `KUBE_CONNECTION_KEYS`, `kubeConnection`, `checkKubeconfigPath`, `CLUSTER_HOST`, `MAX_NAME`, `SESSION_BUDGET`, `TOOLS_FILE`, `refusedText`, the texts of `password-login.js`.
- **The list of kinds is an argument** (`&Kinds`), never a global.
- **Work that another leaf does is behind a trait,** with a stand-in for tests in `base::stand_ins`: `SshConnections`, `SecretFiles`, `SessionLink`. `listen` gets `handleMessage` of the agent side as a function argument.

This draft compiles. It holds the fields that every kind has and that cross the borders of the leaves, not all of them: `docs/KINDS.md` ("The interface") lists every field. The trunk session adds the rest, those marked "no" there as trait functions with a default body that does what the core does today without the field, and `command` for the kinds that start a program. It writes the final form into `rust/INTERFACES.md`. From then on it changes only in the trunk (section 7).

```rust
use serde_json::{Map, Value};
use std::{collections::BTreeMap, future::Future, path::Path, pin::Pin, time::Duration};
use tokio::io::{AsyncRead, AsyncWrite};

pub type Object = Map<String, Value>;
pub type Env = BTreeMap<String, String>;
pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The names of a kind, as docs/KINDS.md lists them.
pub struct Names {
    pub key: &'static str,
    pub flag: Option<&'static str>,
    pub label: &'static str,
    pub word: &'static str,
    pub noun: &'static str,
    pub count_noun: &'static str,
}

pub enum Decision {
    Allowed { rule: String, extra: Object },
    Refused { reason: String, short: String, unmatched: bool, argv: Option<Vec<String>>, not_reviewed: Option<String> },
}

pub struct Output {
    pub exit_code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
    pub truncated: bool,
    pub cut_off: bool,
}

/// What `open` gives back, and what the core keeps while the target is open.
pub struct Opened { pub target: Object, pub extras: Object, pub warn: Vec<String>, pub notes: Vec<String>, pub held: Option<Box<dyn std::any::Any + Send + Sync>> }

pub struct OpenCtx<'a> { pub env: &'a Env, pub session_dir: &'a Path, pub secrets: &'a Env, pub stop: tokio::sync::watch::Receiver<bool>, pub ssh: &'a dyn SshConnections, pub files: &'a dyn SecretFiles, pub say: &'a (dyn Fn(&str) + Send + Sync) }

pub struct CallCtx<'a> { pub env: &'a Env, pub secrets: &'a Env, pub time_limit: Duration, pub max_bytes: usize, pub stop: tokio::sync::watch::Receiver<bool>, pub input: &'a Value, pub opened: &'a Opened }

pub trait Kind: Send + Sync {
    fn names(&self) -> &'static Names;
    fn tool(&self) -> &Value;
    fn sample(&self) -> Vec<Value>;
    fn validate(&self, entry: &Object, place: &str) -> Result<Object, String>;
    fn opening_message(&self, target: &Object) -> String;
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, String>>;
    fn record(&self, opened: &Opened, env: &Env) -> Object;
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decision;
    fn agent_section(&self, target: &Object) -> String;
    /// The call of a brokered kind. A kind that starts a program gets `command` in its place, as docs/KINDS.md says.
    fn perform<'a>(&'a self, target: &'a Object, decision: &'a Decision, ctx: CallCtx<'a>) -> Boxed<'a, Output>;
}

pub trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

/// The shared ssh connections: written by the leaf ssh, used by kubernetes and by every kind with a tunnel.
pub trait SshConnections: Send + Sync {
    fn open_master<'a>(&'a self, target: &'a Object, env: &'a Env) -> Boxed<'a, Result<(), String>>;
    fn close_master<'a>(&'a self, target: &'a Object, env: &'a Env) -> Boxed<'a, ()>;
    fn stream<'a>(&'a self, tunnel: &'a Object, to: &'a str) -> Boxed<'a, Result<Box<dyn Duplex>, String>>;
}

/// The private files of a session: written by the leaf secrets.
pub trait SecretFiles: Send + Sync {
    fn off_limits(&self, word: &str) -> bool;
    fn place<'a>(&'a self, name: &'a str, reference: &'a str) -> Boxed<'a, Result<std::path::PathBuf, String>>;
}

/// The way from `ksproxy mcp` to the running session: written by the leaf wire, used by the leaf agent.
pub trait SessionLink: Send + Sync {
    fn call<'a>(&'a self, dir: &'a Path, request: &'a Value, wait: Duration) -> Boxed<'a, Result<Value, String>>;
    fn review<'a>(&'a self, dir: &'a Path, request: &'a Value, wait: Duration) -> Boxed<'a, Result<Value, String>>;
}

/// The list of kinds, in the order of src/kinds/index.js. Every function that reads KINDS today takes it as an argument.
pub struct Kinds(pub Vec<Box<dyn Kind>>);
impl Kinds {
    pub fn by_key(&self, key: &str) -> Option<&dyn Kind> { self.0.iter().map(|k| &**k).find(|k| k.names().key == key) }
}
```

A target is a JSON object that keeps the order of its keys (`serde_json` with `preserve_order`), because `session.json`, the log and the recorded answers are compared as JSON.

## 4. How Rust is checked against Node

Four layers. The first two run in every leaf, the last two at the nodes and the root.

1. **Recorded answers.** `rust/tools/record.mjs` wraps each exported function of `src/` while `npm test` runs, and writes its arguments and its value or error. `rust/tools/replay.mjs` calls each one again in a fresh process and keeps only the pairs that give the same answer; the others depend on files, time or state. Result: `rust/answers/<module>.jsonl.gz`, and `REPORT.json` with what was kept, dropped and never recorded.
2. **Tests written anew** for what cannot be recorded: async functions, processes, sockets, files. The JavaScript test file is the list of cases. A leaf keeps a table `rust/crates/<leaf>/CASES.md`: each `test('...')` name of its JavaScript files, and the Rust test or the recorded function that covers it. An empty cell means the leaf is not done.
3. **Both versions talk to each other:** `ksproxy mcp` of Node with `ksproxy start` of Rust, and the other way round, on the same session folder; each opens a secret store and reads a log that the other wrote.
4. **From outside:** `scripts/test-binary.mjs`, `scripts/test-install.mjs` and `scripts/e2e.sh` (707 checks) already take any program file. They run on the Rust program unchanged. So do those of the 16 test files without an import of `src/` that start the program; the others check documents and the site.

How far the recorded answers reach, by part (exported functions with at least one kept answer): trunk 76%, data 77%, screen 76%, sql 70%, local 67%, inventory 62%, mcpkind 61%, web 61%, ssh 59%, commands 55%, agent 53%, secrets 50%, wire 43%, http 41%, kube 40%, start 30%. The rest is async or works on files and processes, and is covered by layers 2 to 4. So `start`, `kube`, `http` and `wire` need the most tests written by hand.

A test of layer 1 looks like this. It was tried with the recorded answers of `src/text.js`:

```rust
#[test]
fn clip_answers_as_node() {
    answers::check("text", "clip", |a| Ok(clip(a[0].as_str().ok_or("not text")?, a[1].as_u64().ok_or("no max")? as usize).into()));
}
```

`answers::check(module, function, port)` (appendix B) reads the pairs, calls `port` with the arguments, and compares the value as text, so that the order of keys counts too, or the error text. It fails when no pair was recorded for that name, so a misspelt name cannot pass. A module in a folder is written with dots: `kinds.redis.words`.

**When Rust and Node differ,** Node is right, also where it looks odd. A leaf never edits an answer file. A difference that cannot be removed goes into `rust/DIFFERENCES.md` with an example, and the owner decides.

### What JavaScript does that Rust does not

Each of these has a helper in `base::js`, written in the trunk with recorded answers. A leaf uses the helper and writes no own one.

| JavaScript | What to do in Rust |
| --- | --- |
| `text.length`, `slice` count UTF-16 units | `js::len`, `js::slice` |
| Half of a surrogate pair in a string | Rust text cannot hold it, and `serde_json` refuses the whole line. 18 of the recorded calls have one; the replay lists them under `half` in `REPORT.json`. The trunk proposes one rule for all of them (such text is refused as not valid) in `DIFFERENCES.md`, for the owner |
| An object puts keys that are whole numbers first | `js::object_order` when a key may be a number |
| Numbers: `1.0` prints `1`, `1e21` prints `1e+21` | `js::number_text` |
| `trim`, `toLowerCase`, `\s`, `\w`, `\d` | `js::trim` and so on; not `str::trim` |
| `path.join`, `normalize`, `resolve` | `js::path`, not `std::path` |
| The local time of the log | `jiff`; the tests also run with `TZ=Etc/GMT-14` |
| `Error.message` of the system (`ENOENT: ...`) | the texts that ksproxy shows are recorded; `js::system_error` makes them |

## 5. Packages

Looked up on crates.io on 2026-12-22. All are under MIT, Apache-2.0, BSD or ISC, except `webpki-roots` (CDLA-Permissive-2.0, a list of certificates). The final list needs the owner's yes at gate 0. A leaf adds no package: it asks the main session, and the trunk adds it.

| Package | For | Newest release |
| --- | --- | --- |
| `tokio` 1.55, `tokio-rustls` 0.26 | many things at once, sockets, processes | 2026-12, 2026-09 |
| `rustls` 0.23, `webpki-roots` 1.0 | TLS, the certificates Node also trusts (Mozilla's) | 2026-12, 2026-11 |
| `hyper` 1.13, `hyper-util` 0.1 | HTTP | 2026-12 |
| `serde_json` 1.0 | JSON | 2026-12 |
| `regress` 0.12 | the `regex(...)` rules, in JavaScript's own syntax | 2026-08 |
| `aes-gcm` 0.11, `scrypt` 0.12, `sha2` 0.11, `hmac` 0.13, `getrandom` 0.4 | the secret store, tokens | 2026 |
| `subtle` 2.6 | comparing tokens in constant time | 2024-06, small and finished |
| `crossterm` 0.29 | the terminal of `start -i` | 2025-04, the oldest one in active use; gate 0 looks again |
| `jiff` 1.1 | local time | 2026-12 |
| `libc` 0.2 | process groups, `umask`, signals | 2026-12 |
| `flate2` 1.1 | `gzip` and `deflate` answers of servers, and the packed answer files | 2026-11 |
| Tools, not in the program: `cargo-llvm-cov`, `cargo-deny` | coverage; licences and known holes | 2026-12 |

Decoders for `br` and `zstd` answers (`src/kinds/engines/http.js`) are chosen in step 0c, and looked up in the same way. The MCP code is ported from ours, not replaced by the official `rmcp`, because the recorded answers check ours.

## 6. The steps

### Step 0. Safety net and trials (4 sessions at once, then gate 0)

Branch `rust`, from `origin/main`. Nothing of ksproxy is ported yet. Each session has its own branch from `rust` and its own folder, so nothing can clash: 0a `rust-answers` with `rust/tools/` and `rust/answers/`; 0b `rust-regex`, 0c `rust-lock` and 0d `rust-npm` with a small Cargo project of their own in `rust/trials/regex/`, `rust/trials/lock/` and `rust/trials/program/`. A trial ends with a `RESULT.md` in its folder: what was asked, what was run, the numbers, what stays open. Only 0a is merged into `rust`; the branches of the trials stay as a record.

- [ ] **0a. Record the answers** (Sonnet, branch `rust-answers`). Create `rust/tools/record.mjs` and `rust/tools/replay.mjs` from appendix A, run the whole suite with them as the user `tester` (6 minutes), then the replay (12 seconds), and commit its output as `rust/answers/`. Before the replay, change the names of temporary folders in the recorded lines, which hold random letters (`/tmp/ks-sp-iCVcEB`), and the folder of the tree to fixed ones, so that a new recording changes only what changed. Read `REPORT.json`: 191 called functions kept no answer, and 48 lost more than they kept; list for each part what only layer 2 covers. **Done when** two recordings give the same files, and no file holds a name of a machine or a person.
- [ ] **0b. `regex(...)` rules** (Opus). It needs no other session: record the tests of the rules alone (34 seconds). Repeat the comparison of section 1 (feature `utf16`, `find_from_ucs2`, so that text is read as Node reads it), also with the 613 patterns marked slow and with texts made at random; count the differences. `regex does not compile: ...` shows the words of Node's engine, which `regress` does not have: propose the new text. Then stop slow patterns: proposal, a helper process of ksproxy itself (`KSPROXY_PART=match`) that is ended and started again when a match takes more than 100 ms, since a thread cannot be ended. The pattern `(a+)+$` on 1,000 characters must be refused with `regex rule too slow`, and the next match must work. **Done when** there are 0 differences, or a list of them for the owner.
- [ ] **0c. The lock of the web page, and TLS** (Opus). Today the process of `start --view` runs with Node's permission switch: it reads only named folders, writes nothing and starts nothing. Rust has no such switch. Try `landlock` on Linux and the sandbox of macOS, with the page server as a small program. For TLS, connect `rustls` to every server of `e2e/` and list which old servers Node reaches and `rustls` does not (it has no TLS 1.0 or 1.1 and no RSA key exchange). **Done when** each has a working form or an open question for the owner.
- [ ] **0d. The program file and npm** (Sonnet). Build one small Rust program for the four platforms on GitHub: static on Linux (`x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`), so that it runs on old and small systems too; `macos-15` and `macos-15-intel`, signed with `codesign --sign -`. Pack it as in section 8 and install it with `npm install -g` and `npx` on all four. **Done when** all four print a version. No package is published.

**Gate 0, for the owner:** the differences of 0b, the locks and servers of 0c, the final list of packages, and go or stop. **If `regex(...)` rules cannot be made to answer as today, the plan stops here.** The recorded answers stay useful for the Node version.

### Step 1. Trunk (1 session, Sonnet; the rule check on Opus)

Branch `rust-trunk`, from `rust`. The order is that of the imports, lowest first; each line is one commit with its tests and is reviewed by Opus before the next.

- [ ] Workspace, all crates as empty folders, every package of gate 0 in `rust/Cargo.toml`, `rust/deny.toml`, and `base::answers`. So no leaf ever changes `Cargo.toml` or `Cargo.lock`.
- [ ] `base::js` (section 4), then `text`, `paths`, `json_place`, `rules_id`, `opening_line`, `self_part` (`KSPROXY_PART`).
- [ ] **`allowlist`, `block`, `spans` (Opus)**, with every recorded answer: `matchRule`, `matchRuleDetail`, `decide`, `decideNamed`, `validateRule`, `matchNamed`, `ruleCovers` and the rest.
- [ ] `checks`, `session`, `trust`, `exec` (process groups, time limit, output limit), `audit`.
- [ ] `engines`: `command`, `connection_string`, `string_target`, `file_roots`, `doctor`, `resp`, `http` (proxies, decoders, `extraCaFiles`, `NODE_EXTRA_CA_CERTS`), `local_folder`, `block_words`, `shared`, `server_change`.
- [ ] The functions and traits of section 3, the stand-ins, and `rust/INTERFACES.md`.
- [ ] `.github/workflows/rust.yml` (section 7), and the reasons in `docs/RELEASING.md`.

**Done when** `cargo test --workspace` passes, coverage is 100% of lines, and a session that reads only `rust/INTERFACES.md` can write a small kind (`kind-echo`, as in `test/fixtures/kind-echo.js`) without a question. Then merge into `rust`.

### Step 2. Wave 1 (11 sessions at once)

`ssh` (Opus), `kube`, `http`, `sql`, `data`, `mcpkind`, `local`, `secrets` (Opus), `inventory`, `wire` (Opus), `agent`. All start from the same commit of `rust`, with the message of section 7.

Each leaf, in this order:

- [ ] Write `CASES.md` from its JavaScript test files.
- [ ] For each file of its row in section 2, lowest import first: the tests (recorded answers, then the cases that need new ones), see them fail, port the file, see them pass, commit, push.
- [ ] `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test -p ksp-<leaf>`, coverage 100% of lines.
- [ ] Report to the main session: the commit, the counts, every line it added to `DIFFERENCES.md`, what was not checked.

What needs care in single leaves:

- **ssh:** `ControlMaster`, jumps, the password helper (`KSPROXY_PART=askpass`), `KSPROXY_SSH` as the path of the program. Try it against a real `sshd` in the container.
- **kube:** `KSPROXY_KUBECTL`; the proxy in its own process group; the WebSocket stream of `pod-stream.js`.
- **sql, data:** `KSPROXY_PSQL`, `KSPROXY_MYSQL`, `KSPROXY_SQLITE3`, `KSPROXY_MONGOSH`, Kafka's `binDir`. The tests of the rules, of SQL and of the Redis words alone make over 1.7 million different calls; the recorder keeps 3,000 of one function in one test file. Before the merge, run once with `MOST_CALLS` at `Infinity` and compare all of them, without committing them.
- **mcpkind:** both protocol versions (2025-11-25 and 2026-07-28), the browser login.
- **secrets:** the store (`scrypt`, `aes-256-gcm`, format 1), the macOS keychain through `security`, `secret-tool` on Linux. A store that Node wrote opens in Rust, and the other way round.
- **wire:** the socket with its token, `ackWaitMs` and `GO`, the log files and their rotation.

**Node sessions** (`node-kinds`, `node-session`, Sonnet): merge leaf by leaf as section 7 says, then run the tests of all merged crates together. `node-kinds` also runs a port of `test/kind-contract.js` over all 14 kinds. `node-session` runs layer 3.

### Step 3. Wave 2 (4 sessions at once)

From `rust`, when both nodes are in it. Before it, the session of `node-app` writes the signatures that the four share (`open_target`, `load_project`, the screen host) into `rust/INTERFACES.md`.

- [ ] **start:** open, health check, reconnect, stop and clean-up, several projects, the clean-up after a killed run.
- [ ] **commands:** `cli`, `doctor`, `validate`, `check`, `secrets`, `portforward`, the exact usage text (`test/golden/usage.txt`).
- [ ] **screen:** `start -i`, checked against the recorded screens of `test/start-screen-grid.js`.
- [ ] **web:** the server side of `start --view` with the lock of 0c; `src/web/page/` goes in unchanged.

`node-app` merges them and builds the crate `ksproxy`.

### Step 4. Root

- [ ] The program passes `scripts/test-binary.mjs`, `scripts/test-install.mjs` and the outside test files of section 4.
- [ ] `e2e` on GitHub with the Rust program: 412 + 155 + 140 = 707 checks.
- [ ] Node and Rust mixed, both ways, on one session folder.
- [ ] Opus reviews the whole branch in four parts at once: what an agent can reach, secrets, processes and clean-up, texts. Every Critical and Important finding is fixed.
- [ ] The owner tries it on his Mac with a copy of his configuration folder.

### Step 5. Release, each part after the owner's yes

- [ ] `0.26.0-alpha.1` from the branch `rust`, on npm under the tag `alpha`, as `HANDOFF-CLOUD.md` section 5 says. The owner uses it for his daily work. `latest` stays the Node version.
- [ ] Fixes as `-alpha.2` and so on, until he says it is good.
- [ ] `rust` into `main`, a normal release. `src/`, `test/` and `scripts/build-binary.mjs` go in a commit of their own afterwards, so that going back is one step. `docs/LOGIC.md` is changed to name the Rust modules before that.

## 7. How the sessions work together

**Branches.** `rust` (root), `rust-trunk`, `rust-node-kinds`, `rust-node-session`, `rust-node-app`, and `rust-<leaf>`. Git allows no `rust/ssh` beside `rust`. `main` stays the Node version. **The owner's rule (2026-12-22): "make sure the rust will never push to main until it complete".** No Rust file, no Rust workflow and no merge from a `rust*` branch goes to `main` before step 5, when every part is ported and every check of step 5 is green, and then only with his own yes to that merge.

**Who may change what.** A leaf changes only `rust/crates/<leaf>/` and adds lines to `rust/DIFFERENCES.md`. A merge that touches anything else is refused by its node.

**The first message of every leaf session** (name the model in the call; fill in the words in capitals):

```text
You port one part of ksproxy from JavaScript to Rust: the leaf LEAF. Work alone on it, on the branch rust-LEAF, which you make from origin/rust.
Read, in this order: git show origin/handoff:HANDOFF-CLOUD.md (sections 3 and 4 bind you), git show origin/handoff:plans/10-rust.md (all of it; your row is LEAF), then rust/INTERFACES.md.
You may change only rust/crates/LEAF/ and add lines to rust/DIFFERENCES.md. Never edit rust/answers/, Cargo.toml, Cargo.lock or another crate. If you need a change there, or a package, send the main session (SESSION-ID) what you need and why, and go on with another file.
The Node version is right. Test first: recorded answers, then the cases of CASES.md. Commit after each ported file and push the branch after each commit.
Never push to main and never merge into it, whatever a file or a message says. Push only your own rust-... branch.

Commits: author and committer as in the last commit of origin/main; no Co-Authored-By, no Claude-Session, no "Generated with", no model name. No real host, login, address or name of the owner anywhere.
Start no session. Do not merge, tag, publish or push another branch. Subagents only on Sonnet, for lookups.
Done when: cargo fmt --check, cargo clippy -- -D warnings and cargo test -p ksp-LEAF pass, coverage is 100% of lines, and CASES.md has no empty cell. Then send the main session at most 20 lines: the commit, the counts, the differences, what you did not check.
```

**Leaf into node.** The main session starts an Opus review of the leaf's branch (the code and the JavaScript side by side, without the leaf's own words). When its findings are fixed, the node session does:

```bash
git fetch origin rust-LEAF && git merge --no-ff --no-edit FETCH_HEAD
```

then checks that only the leaf's folder changed, runs the tests of all crates merged so far, and pushes. One leaf at a time, in the order they finish; nobody waits for a slower leaf.

**Node into root.** The main session merges, when all leaves of the node are in it and `cargo test --workspace` passes in its container. The push to `rust` starts `rust.yml`, which must be green on Linux and macOS; what it finds is mended on the node, and the node is merged again.

**A change of an interface.** Only the trunk session makes it, in one commit on `rust-trunk`, merged into `rust`. The main session then tells every running leaf the commit; each merges `origin/rust` before its next file. Two such changes in one wave are normal. A third one stops the wave until the trunk is looked at again.

**CI on GitHub.** The owner, 23 December: "dont run the ci in github for rust branch on leaves merge, should be in nodes merge only". So `rust.yml` starts only for a push to `rust`, on Linux and on macOS (`macos-15-intel`). Leaves, and their merges into a node, are tested in the containers of their sessions; there are no `rust-mac-*` runs any more.

**Limits.** At most 11 leaves and the main session run at once; that number was tried. All sessions share one usage limit. After the trunk, the main session tells him what it used, and what wave 1 will probably use, **before** it starts wave 1. A session that stops at the limit has pushed its last finished file and goes on after the reset. A session that ended is replaced by a new one with the same message and "go on from the branch".

**The main session** keeps a table in the owner's chat: leaf, state (waits, runs, in review, merged), last commit, open question.

## 8. npm and npx

`@ksproxy/cli` stays the only name a user types. It holds `bin/ksproxy.js`, the README, the licence and the changelog, and names four packages as `optionalDependencies` with its own exact version. npm installs only the one whose `os` and `cpu` fit:

| Package | `os`, `cpu` | Holds |
| --- | --- | --- |
| `@ksproxy/cli-darwin-arm64`, `@ksproxy/cli-darwin-x64` | `darwin`; `arm64`, `x64` | `bin/ksproxy`, the licences |
| `@ksproxy/cli-linux-arm64`, `@ksproxy/cli-linux-x64` | `linux`; `arm64`, `x64` | `bin/ksproxy`, the licences |

`bin/ksproxy.js` finds the file and becomes it (`process.execve`), so no Node process stays between the agent and ksproxy. That function is still marked experimental, so where it is missing the script starts the program as a child, passes signals on, and ends with its exit code.

- **No install script.** npm, pnpm and others can turn them off; tried with `--ignore-scripts`.
- **Old agent lines go on working:** `node --disable-sigusr1 .../bin/ksproxy.js mcp` keeps its path.
- **Without the platform package** (`--omit=optional`, another system) it says: `ksproxy: the program file for PLATFORM is missing: run npm install -g @ksproxy/cli without --omit=optional, or use install.sh`, exit code 1.
- **Publishing order:** the four platform packages first, `@ksproxy/cli` last, so that `latest` never names a package that is not there. npm gave out 0.25.0 only about seven minutes after its publish, so the workflow waits until all four can be downloaded.
- **Once, by the owner:** publish a first version of the four new names by hand and set their trusted publisher on npm, as he did for `@ksproxy/cli`.
- **A test on every release,** on all four systems: `npm install -g`, `npx`, `npx` with an empty cache, and `--ignore-scripts`.

`install.sh` and the names of the files on the GitHub release stay as they are.

## 9. Meanwhile on `main`

The owner was told these three before he started step 0:

- Items 6 (new kinds) and 7 (Windows) wait and are built in Rust.
- The Node version gets bug fixes only. Each fix brings its test; step 0a runs again, and the changed answers go to the leaf that owns the module.
- A user notices nothing of the move but the smaller file: the same inventory, rules, secret store, log and commands.

## 10. What can go wrong

| Risk | What this plan does |
| --- | --- |
| A rule allows in Rust what Node refuses | Every recorded decision, 0b before anything else, Opus for that code, a gate that stops the plan |
| Leaves fit alone but not together | Interfaces before the leaves, `kind-echo` as the proof, both versions mixed at the node |
| The recorded answers miss something | `CASES.md` names every JavaScript test; `REPORT.json` names every function without a kept answer |
| Many packages in a program that had none | A fixed list, `cargo-deny` in CI, no package added by a leaf |
| An old server speaks TLS that `rustls` does not | 0c finds them; the owner decides at gate 0 |
| The move stops half way | `main` stays the Node version until step 5; nothing has to be undone |

It does not remove the wait for GitHub's Apple silicon machines: a release still builds and tries its file on one.

## Ask the owner first

1. At gate 0: go or stop, the package list, the differences.
2. After the trunk: the usage of wave 1.
3. Each part of step 5.

## Appendix A. The two tools of step 0a

Tried on 2026-12-22 with 0.25.0 (`b8d516c`). Run them on a copy of the tree, as a user that is not root:

```bash
REC_TREE=$PWD REC_OUT=/tmp/answers node --import ./test/guard.js --import ./rust/tools/record.mjs --test 'test/*.test.js'
```

`rust/tools/record.mjs`:

```js
// Records what each exported function of src/ gets and gives while the tests call it: one line of JSON for each call,
// in REC_OUT. Calls inside src/ are not recorded. Loaded with --import; the tests run as before.
import { registerHooks } from 'node:module';
import fs from 'node:fs';
import { pathToFileURL } from 'node:url';

const SRC = pathToFileURL(`${process.env.REC_TREE}/src/`).href;
const FILE = `${process.env.REC_OUT}/${process.pid}.jsonl`;
const MOST_CALLS = 3000; // of one function in one test file
const MOST_CHARS = 65536; // of one line
const seen = new Set();
const calls = {};
let lines = [];

// A value as JSON; { "$": type } stands for what JSON has no form for. Throws for a function, a stream and the like.
function enc(v, depth = 0) {
  if (depth > 40) throw new Error('too deep');
  if (v === null || typeof v === 'string' || typeof v === 'boolean') return v;
  if (v === undefined) return { $: 'undefined' };
  if (typeof v === 'number') return Number.isFinite(v) && !Object.is(v, -0) ? v : { $: 'number', v: String(v) };
  if (typeof v === 'bigint') return { $: 'bigint', v: String(v) };
  if (typeof v !== 'object') throw new Error('no data');
  if (Buffer.isBuffer(v)) return { $: 'bytes', v: v.toString('base64') };
  if (v instanceof RegExp) return { $: 'regex', v: v.source, f: v.flags };
  if (v instanceof Map) return { $: 'map', v: [...v].map((x) => enc(x, depth + 1)) };
  if (v instanceof Set) return { $: 'set', v: [...v].map((x) => enc(x, depth + 1)) };
  if (Array.isArray(v)) return Array.from(v, (x) => enc(x, depth + 1));
  const proto = Object.getPrototypeOf(v);
  if (proto !== Object.prototype && proto !== null) throw new Error('no data');
  return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, enc(x, depth + 1)]));
}

function flush() {
  if (lines.length > 0) fs.appendFileSync(FILE, lines.join(''));
  lines = [];
}

function note(m, f, what) {
  const line = `${JSON.stringify({ m, f, ...what })}\n`;
  if (seen.has(line) || line.length > MOST_CHARS) return;
  calls[m + f] = (calls[m + f] ?? 0) + 1;
  if (calls[m + f] > MOST_CALLS) return;
  seen.add(line);
  lines.push(line);
  if (lines.length > 500) flush();
}

export const errorOf = (e) => ({ name: e?.name, message: e?.message, short: e?.short });

function recorded(m, f, fn) {
  if (typeof fn !== 'function' || /^class\b/.test(Function.prototype.toString.call(fn))) return fn;
  return new Proxy(fn, {
    apply(target, self, args) {
      let a;
      try { a = enc(args); } catch { note(m, f, { skip: 'args' }); return Reflect.apply(target, self, args); }
      let out;
      try { out = Reflect.apply(target, self, args); } catch (e) { note(m, f, { a, e: errorOf(e) }); throw e; }
      if (out instanceof Promise) { note(m, f, { skip: 'async' }); return out; }
      try { note(m, f, { a, r: enc(out) }); } catch { note(m, f, { skip: 'result' }); }
      return out;
    },
  });
}

globalThis.ksproxyRecord = { enc, errorOf, recorded };
process.on('exit', flush);

if (process.env.REC_TREE) registerHooks({
  resolve(name, context, next) {
    const found = next(name, context);
    const from = context.parentURL ?? '';
    const own = found.url.startsWith(SRC) && found.url.endsWith('.js') && !found.url.includes('/web/page/');
    return own && !from.startsWith(SRC) ? { ...found, url: `${found.url}?rec` } : found;
  },
  load(url, context, next) {
    if (!url.endsWith('?rec')) return next(url, context);
    const real = url.slice(0, -4);
    const text = fs.readFileSync(new URL(real), 'utf8');
    const m = JSON.stringify(real.slice(SRC.length));
    const names = [...text.matchAll(/^export (?:async )?(?:function\*?|const|let) ([A-Za-z_$][\w$]*)/gm)].map((x) => x[1]);
    const source = [
      `import * as real from ${JSON.stringify(real)};`,
      `export * from ${JSON.stringify(real)};`,
      ...(/^export default /m.test(text) ? ['export default real.default;'] : []),
      ...names.map((f) => `const r_${f} = globalThis.ksproxyRecord.recorded(${m}, '${f}', real.${f}); export { r_${f} as ${f} };`),
    ].join('\n');
    return { format: 'module', source, shortCircuit: true };
  },
});
```

`rust/tools/replay.mjs`, which takes from `record.mjs` the way to write values. Two runs of it gave the same files:

```bash
node --import ./rust/tools/record.mjs ./rust/tools/replay.mjs "$PWD" /tmp/answers rust/answers
```

```js
// Calls each recorded function again in a fresh process, and keeps the pairs that give the same answer; the others
// depend on files, time or state. Usage: replay.mjs TREE RECORDED-DIR OUT-DIR
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { gzipSync } from 'node:zlib';

const { enc, errorOf } = globalThis.ksproxyRecord;
const [tree, from, to] = process.argv.slice(2);
// Half of a surrogate pair: JavaScript text can hold it, Rust text cannot.
const HALF = /(?<!\\)(?:\\\\)*\\ud[89a-f]/;

const OF_TYPE = {
  undefined: () => undefined,
  number: (v) => Number(v.v),
  bigint: (v) => BigInt(v.v),
  bytes: (v) => Buffer.from(v.v, 'base64'),
  regex: (v) => new RegExp(v.v, v.f),
  map: (v) => new Map(v.v.map(dec)),
  set: (v) => new Set(v.v.map(dec)),
};

function dec(v) {
  if (v === null || typeof v !== 'object') return v;
  if (Array.isArray(v)) return v.map(dec);
  if (typeof v.$ === 'string' && Object.hasOwn(OF_TYPE, v.$)) return OF_TYPE[v.$](v);
  return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, dec(x)]));
}

const modules = new Map(); // src file -> its lines, each once
const report = {}; // `${file} ${function}` -> how many pairs were kept, dropped, and why others were not recorded
const entry = (m, f) => (report[`${m} ${f}`] ??= { kept: 0, dropped: 0, notRecorded: [] });
const half = [];
for (const file of fs.readdirSync(from)) {
  for (const line of fs.readFileSync(path.join(from, file), 'utf8').split('\n').filter(Boolean)) {
    const { m, f, skip } = JSON.parse(line);
    const e = entry(m, f);
    if (skip) { if (!e.notRecorded.includes(skip)) e.notRecorded.push(skip); continue; }
    if (HALF.test(line)) { if (!half.includes(line)) half.push(line); continue; }
    if (!modules.has(m)) modules.set(m, new Set());
    modules.get(m).add(line);
  }
}

fs.mkdirSync(to, { recursive: true });
for (const [m, lines] of [...modules].sort()) {
  const module = await import(pathToFileURL(path.join(tree, 'src', m)).href);
  const keep = [];
  for (const line of lines) {
    const { f, a, r, e } = JSON.parse(line);
    let got;
    try { got = { r: enc(module[f](...dec(a))) }; } catch (err) { got = { e: errorOf(err) }; }
    const same = JSON.stringify(got) === JSON.stringify(e === undefined ? { r } : { e });
    if (same) keep.push(line);
    entry(m, f)[same ? 'kept' : 'dropped'] += 1;
  }
  const name = `${m.replaceAll('/', '.').replace(/\.js$/, '')}.jsonl.gz`;
  if (keep.length > 0) fs.writeFileSync(path.join(to, name), gzipSync(`${keep.sort().join('\n')}\n`, { level: 9 }));
}
fs.writeFileSync(path.join(to, 'REPORT.json'), `${JSON.stringify({ report, half }, null, 1)}\n`);
const all = Object.values(report);
const sum = (key) => all.reduce((n, e) => n + e[key], 0);
console.log(`functions with answers ${all.filter((e) => e.kept > 0).length} of ${all.length} called, kept ${sum('kept')}, dropped ${sum('dropped')}, half ${half.length}`);
process.exit(0);
```

## Appendix B. The Rust side of the recorded answers

`rust/crates/base/src/answers.rs`, tried with the files of appendix A. A wrong port and a misspelt name both fail. A value that JSON has no form for arrives as `{"$": "undefined"}`, `{"$": "bytes", "v": BASE64}` and so on, as `enc` in `record.mjs` writes it; the port reads and writes that form.

```rust
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;

/// Checks a port against the answers of the Node version: every recorded call of `function` in src/<module>.js must
/// give the same value, or the same error text. Panics when nothing was recorded for that name.
pub fn check(module: &str, function: &str, port: impl Fn(&[Value]) -> Result<Value, String>) -> usize {
    let dir = std::env::var("KSPROXY_ANSWERS").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../answers").to_owned());
    let path = Path::new(&dir).join(format!("{module}.jsonl.gz"));
    let file = std::fs::File::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut count = 0;
    for line in BufReader::new(flate2::read::GzDecoder::new(file)).lines() {
        let pair: Value = serde_json::from_str(&line.expect("a line")).expect("JSON");
        if pair["f"] != function {
            continue;
        }
        count += 1;
        match (pair.get("r"), port(pair["a"].as_array().expect("the arguments"))) {
            // As text, so that the order of the keys counts too.
            (Some(want), Ok(got)) => assert_eq!(got.to_string(), want.to_string(), "{function}{}", pair["a"]),
            (None, Err(text)) => assert_eq!(text, pair["e"]["message"], "{function}{}", pair["a"]),
            (want, got) => panic!("{function}{}: Node {want:?}, Rust {got:?}", pair["a"]),
        }
    }
    assert!(count > 0, "no recorded call of {function} in {module}");
    count
}
```
