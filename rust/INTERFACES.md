# The interfaces between the parts

What a session that writes one part needs. It may change only its own crate and add lines to `DIFFERENCES.md`; a change here, in `ksp-base`, in a `Cargo.toml` or a package it needs, it asks of the main session.

**Contents:** [Rules for a part](#rules-for-a-part) · [Where the shared functions go](#where-the-shared-functions-go) · [A kind of target](#a-kind-of-target) · [The tests of a part](#the-tests-of-a-part) · [Broken targets](#what-the-shared-functions-do-with-a-broken-target) · [Not there yet](#not-there-yet) · [ksp-base](#ksp-base) · [The engines](#the-engines) · [Wave 2](#wave-2)

## Rules for a part

**The Node version is right.** Test first: the recorded answers (`answers::check`), then each case of the JavaScript tests, in `CASES.md`. `answers` is behind a feature that the dev-dependencies of each crate switch on.

**JSON, text, numbers** (`clippy.toml` refuses the Rust forms):

- Read JSON with `js::parse` only; write it with `js::stringify` or `js::stringify_pretty`. Never write a `Value` with `{}` or `to_string()`, and never `text.parse::<Value>()`: clippy does not see these two.
- White space and case: `js::trim`, `js::split_space`, `js::lower`, `js::upper`. Length and pieces count UTF-16 units: `js::len`, `js::slice`, `js::Units`. Order of `sort()`: `js::compare_units`.
- Paths: `js::path`, not `std::path`. Error texts of the system: `js::system_error`.
- A value built in Rust from data goes through `shared::too_deep` before `js::stringify`.

**Processes and the terminal:**

- `main` calls `exec::at_start()` first, before any thread, as Node does at its own start: a descriptor that ksproxy inherited (`3<secret` in the shell that started it) goes to no program it starts, while ksproxy itself still reads `/dev/fd/N`; a signal that was handed over ignored (`nohup`, `&` in a script) has its default again, and none stays blocked. A test helper that stands for ksproxy calls it too.
- A bind that only looks whether a port is free holds `started::starting()` while its listener lives: a program that another thread forks holds the listener until its exec, and the port seems taken (seen in 1,640 of 3,000 looks).
- A process group is ended with `session::end_group(leader)`, never with one SIGKILL: macOS misses a child that is being forked while the signal goes through the group. It blocks a few ms as a rule, 100 ms at most, needs no runtime, and no lock is held around it. Who must send the first SIGKILL under a lock sends it with `session::signal_group` there, and after the lock calls `session::kill_again(&leaders)` once, with those whose kill succeeded.
- Run a program with `exec::run`. Where a part must spawn by itself: build it with `exec::command` (the whole environment, nothing inherited; on macOS also no descriptor but 0, 1 and 2, so a start that must hand one over has to say so to the trunk), take `started::starting()` before the spawn and give it the program (`Starting::noted`); `None` means ksproxy is ending, so start nothing. A program that runs on its own gets a session of its own (`setsid`), never only a group.
- `exec::run_sync`, `exec::programs_below` and `exec::end_programs` block: from async code call them in `tokio::task::spawn_blocking`.
- `allowlist::decide`, `block::block_refusal`, `Kind::decide` and the like never wait and can take up to 400 ms for each `regex(...)` rule: async code calls them in `tokio::task::spawn_blocking` (in `block_in_place` where the values are borrowed, in a runtime of several threads). Node blocks on them.
- Raw mode is set with `started::RawMode` only.
- A part that listens for SIGINT, SIGTERM or SIGHUP holds a `started::Claim` while it does.
- Leave the program by returning from `main` or through `started::exit`; `std::process::exit` is refused. The program calls `started::open_list` first of all, before it makes its runtime. No profile sets `panic = "abort"`.
- Signal with `session::signal` (one program) or `session::signal_group`.

**Secrets:** a type that holds a secret (a password, a token, an environment with credentials, a connection string, the output of a credential command) has no derived `Debug`: write it by hand with `***` or lengths, with a test. `Env` and `exec::Ran` do.

**Code:** no `unwrap`, `expect` or indexing on data from outside; `unsafe` only where libc needs it, each block with one line on why it is right; comments say why, in short plain sentences. No safety rule that Node does not have.

**`String(value)`** of something from a file or an agent is `js::try_to_text`: None where JavaScript throws (an object with a key "toString"), and then do what Node does with the throw. `js::to_text` is for values that are known.

**Addresses.** `new URL(text)` is `js::url::parse(text)`, with `href()`, `protocol()`, `username()`, `password()`, `hostname()`, `port()`, `pathname()`, `search()`, `hash()`, `origin()` as JavaScript gives them. Do not use the package `url` directly: it reads some addresses otherwise than Node (hosts with `xn--`, `a:/..`, empty pieces of a `file:` path, a user part without a host).

**Builds.** `rust/.cargo/config.toml` keeps `aws-lc-sys` to its own source; a build started outside `rust/` does not read it and sets `AWS_LC_SYS_USE_SYSTEM=0` itself.

**Packages.** The owner accepted a fixed list; `Cargo.toml` of the workspace holds it, and each crate names what its JavaScript files need (`crates/<part>/Cargo.toml`). A part changes neither, and asks the main session for what is missing. No `ring`, no OpenSSL: rustls with aws-lc-rs (`rustls::crypto::aws_lc_rs::default_provider()`); SHA-1 for a WebSocket answer is `aws_lc_rs::digest::SHA1_FOR_LEGACY_USE_ONLY`. `cargo deny check` (`deny.toml`) holds the licences, the advisories and crates.io as the only source.

**Before each push:**

- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test`.
- `./mac-check.sh`: clippy for both Mac targets (`rustup target add aarch64-apple-darwin x86_64-apple-darwin`; no Mac is needed). A plain `cargo check --target ...-apple-darwin` stops in the C code of `aws-lc-sys`.
- Author and committer are those of the last commit of `origin/main`, for merges too (`git config user.name` and `user.email` from `git log -1 origin/main`). No attribution line, no real host, login or name.
- Recorded files hold no home folder, no path and no user name of your machine; the tests also run with another `HOME` and not as root.
- **The Mac.** What differs there: `stat -c` and other GNU options are missing (`ls -ld`); there is no `/proc` (`/dev/fd`); `/tmp` is a link to `/private/tmp`, so compare real paths, and replay recorded `/tmp` folders with `answers::check_in_real_tmp` (`check_marked_in_real_tmp` for calls with a mark), which keeps the length of the recorded paths; `./mac-tmp.sh cargo test --workspace --no-fail-fast` shows on Linux what such a link breaks, so no Mac run is needed for it; a terminal sets `PENDIN` in its flags by itself; `ps` and the machine are slow, so wait for the whole of what you expect, not for its first sign, and test how a time grows, not how many seconds it takes.
- After a push, send the main session the commit and end the turn, so that its messages are seen.

## What changed, for a part that merges

- `SecretFiles` has `remove_target(target)` (`removeTarget`): what implements it adds it.
- `exec::signal_name` and `password_login::look_up_login` (with `Found`, `NotFound`, `Next`, `LookUp`) are in `ksp-base`: a copy in a part goes.
- `Kind::opening_message` takes a third argument, `extra_ca_bundle: Option<&str>`, as `openingMessage(target, context)` of start.js. A kind that does not use it names it `_`.
- `OpenCtx::ssh` and `OpenCtx::files` are `Arc<dyn ...>` (were borrowed): keep a clone in `held` for `close`, or for a `hide` that lives on.
- `MasterOpen::hide` is a `traits::Hide` (an `Arc`): `Arc::new(move |text: &str| files.hide(text))` with a clone of `ctx.files`.
- `login_texts::end_text` and `after_it_got_text` take the exit code as `Option<i32>`; None is written "null", a program that a signal ended.
- `ksp_kube::routes::Again` has `name: Option<String>`, as `ksp_ssh::shared::Again`: what builds it fills the name of what is opened again (`firstServerLabel(key)` of start.js), else the lines and the login of an ssh route say "a tunnel".

## Where the shared functions go

Crates cannot import each other in a circle. In `src/`, `start` and `commands` do, and `web` reaches into `commands`. Three files go elsewhere than the table of the plan says, and then the order is `web` < `start` < `screen` < `commands` (each may use those before it, and all of wave 1).

| Circle | Made by | Where it goes |
| --- | --- | --- |
| start ↔ commands | `start.js`, `start-many.js` use `owner-ports.js` (`ownerForwards`, `ownerPorts`, `withoutLocalPort`, `OWNER_LABEL`); `commands` uses `start` | the whole file into `ksp-start` |
| start ↔ commands | `start.js`, `start-many.js` use `rule-tester.js` (`answerTest`, `makeTestRouter`) | the whole file into `ksp-start` |
| start ↔ commands, web → commands | `start.js` (`recordRules`, `ruleLookup`), `web/state.js` (`ruleLookup`, `ruleTextAt`) and `rule-tester.js` (`rulesAt`) use `rules-history.js` | the whole file into `ksp-web` |

One way only, and they stay: `commands` → `start` (`cli.js`, `doctor.js`, `portforward-cli.js`, `validate.js`: `start`, `startMany`, `loadProject`, `openTarget`, `makeStartTable` and the like), `commands` → `screen` (`makeScreen`), `screen` → `start` (`makeRows`), `screen` → `web` (`fieldsOf`, `rulesOf`), `start` → `web` (`openPage`). `entry.js` is the program crate `ksproxy`; `kinds/index.js` is the crate `ksp-kinds` (`ksp_kinds::all() -> Kinds`), which `ksproxy` takes; every other part gets the list as an argument.

## A kind of target

A kind is a type that implements `traits::Kind`, one function for each field of [docs/KINDS.md](../docs/KINDS.md), which says what each one does. A function shown with `{ ... }` has a body: a kind that does not have the field leaves it out. The complete example is `stand_ins::EchoKind` (test/fixtures/kind-echo.js): names and tool, `validate` with `checks::check_keys` and `checks::check_allow`, `decide` with `allowlist::tokenize_ssh_command` and `allowlist::decide`, `command` with `exec::minimal_env`, `open`, `record`, `agent_section`.

- **A crate** for a kind depends on `ksp-base` (`ksp-base = { path = "../base" }`, and the same with `features = ["answers"]` under `dev-dependencies`, which also gives `stand_ins`).
- **In `validate`,** `place` is the text a message starts with (`echo "say"`); the entry has passed `checks::check_common`. An error is `checks::InventoryError(format!("{place}: ..."))`. The target it gives carries `kind`.
- **`open`** is an async block in `Box::pin`. It tells the owner a thing with `(ctx.say)(text, false)`. Every kind gives `ctx.stop` to all that it waits for in `open`, and then returns, except `ssh` and `kubernetes`: at the begin the terminal ends their ssh, so their login watches it only at a reconnect, with a saved password or with the key alone. `ssh` always gives it to its check of `init`, `kubernetes` in the full screen to its proxy.
- **Before `validate`** the core takes `maxOutputKiB` and `fileRoots` out of the entry and puts them on the target after it. `credentials` reach a kind as references in its old fields (`secret NAME`), which `secrets` must name.
- **`decide`** answers `allowlist::Decision` in a `Decided` (`ruled.into()`), with what `command` or `perform` needs beside it; a reader of words that fails becomes `Decided::from(error)`. After a review the core takes `Decided::reviewed()`.
- **Two ways of a call.** `ksproxy mcp` runs the one program of a call itself: the kind has `command` and `state`. Or the call runs inside `ksproxy start`: the kind says `brokered` and has `perform`, never both. `command`, `postgres`, `mysql`, `sqlite`, `mongodb`, `kafka` and `mcp` start programs and are brokered.
- **`perform` and `probe` get the record** as `target`, `doctor` the inventory target: the address and the like are only in `ctx.opened.target` (http, mcp, plainEnv of command). kafka puts another target into its `Opened`.

**Order and time** (dropping a future ends its work, where Node goes on):

- `open` is always awaited to its end, never raced against `ctx.stop`.
- The future of `SessionLink::call` is always awaited to its end too, never raced and never dropped: a call dropped before its GO is run by nobody and written in no log. To end the wait, use `leave`.
- A `leave` or a `stop` that is true already ends a wait at once, before anything is sent; a sender that is gone is no stop. Wait with `traits::stopped`, which does both.
- The core spawns `perform` and `close`: a `perform` past its limit by 1 s is answered as timed out and runs on, a reconnect waits for it; a `close` past its limit runs on. It takes `Kinds::shared(key)` and `Arc<Opened>` into the task.
- `perform`, `probe`, `hidden_now` and `close` run at the same time on one `&Opened`: state that changes (mcp: live, login, refused, ping) has a lock in `held`. No lock is held over an await.
- At each write of the session files the core calls `session_files` first and `record` after it (mcp shortens the list of tools that its record holds).
- The trial through a tunnel calls `doctor` before `open`: `extras` and `held` are empty then.
- `count` of mcp finds its entry in `entries` by address (`std::ptr::eq`).

- **No `Debug` with a secret:** `OpenCtx`, `CallCtx`, `Opened`, `Performed` and `Spawn` have their own; a type of a part does the same.

```rust
/// The future of a trait function, which `dyn` can hold.
pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The names of a kind, as docs/KINDS.md lists them.
pub struct Names {
    /// The inventory key, and `kind` in the session file.
    pub key: &'static str,
    /// `--<flag>` of start and doctor, or none.
    pub flag: Option<&'static str>,
    /// The kind column of a log line, at most 4 signs.
    pub label: &'static str,
    /// The word of `REFUSED (<word> <name>)`.
    pub word: &'static str,
    /// The word of `unknown <noun> "x"`.
    pub noun: &'static str,
    /// The word of the menu hint, such as "cluster(s)".
    pub count_noun: &'static str,
}

/// The form of the call of a tool (`detailIsArray`, `detailShape`).
pub enum Detail {
    /// One argument, a text (`command`).
    Text,
    /// One argument, a list of words that is not empty (`args`).
    Words,
    /// An object of every argument but the target and the time limit (`detailShape: "object"`); such a kind has
    /// `audited_detail` and `detail_text`.
    Object,
}

/// The MCP tool of a kind.
pub struct Tool {
    pub name: &'static str,
    /// The argument that names the target.
    pub name_key: &'static str,
    /// The argument that holds the call, and the field of the audit entry that records it.
    pub detail_key: &'static str,
    /// What the call is.
    pub detail: Detail,
}

/// Turns true when the work has to stop: Ctrl-C, a signal, a time limit. The `AbortSignal` of the JavaScript.
pub type Stop = watch::Receiver<bool>;

/// `ctx.say(text, how)`: one line about the target. The flag is `how.output`: the line repeats another program.
pub type Say = Arc<dyn Fn(&str, bool) + Send + Sync>;

/// A function that takes one text: an address to open, or a reason.
pub type Hook = Arc<dyn Fn(&str) + Send + Sync>;

/// What `decide` of a kind answers: the answer of the rules, and what the kind keeps for `command` or `perform`.
pub struct Decided {
    // After a review the core takes `reviewed()`: redis tells a reviewed call by `command` being there.
    pub ruled: allowlist::Decision,
    /// The words of the call: what a reviewer is sent, and what `perform` runs.
    pub argv: Option<Vec<String>>,
    /// Why the words are not sent to the reviewer.
    pub not_reviewed: Option<String>,
    /// The command line that is sent (ssh).
    pub command: Option<String>,
    /// What is written before the command line (ssh).
    pub prefix: Option<String>,
    /// What the kind tells its own `perform` (the SQL kinds).
    pub run: Object,
}

/// What a brokered call gave (`perform`).
pub struct Performed {
    pub exit_code: Option<i32>,
    /// The decoded text: the log records its size.
    pub stdout: String,
    pub stderr: String,
    /// The status of the web answer (http, elasticsearch, rabbitmq), for the log.
    pub http_status: Option<u16>,
    pub timed_out: bool,
    /// A reader stopped at the read limit.
    pub truncated: bool,
    /// The output ended before the service finished it.
    pub cut_off: bool,
    /// stderr is a text of the kind itself, whole.
    pub own_stderr: bool,
}

/// The one process of a call of a kind that is not brokered (`command`). The core runs it with `exec::run`.
pub struct Spawn {
    pub program: String,
    pub args: Vec<String>,
    /// The whole environment of the program.
    pub env: Env,
    pub cwd: Option<String>,
    /// What goes to its standard input.
    pub input: Option<Vec<u8>>,
}

/// What `open` gives back, and what the core keeps while the target is open. It is never written anywhere.
pub struct Opened {
    /// The inventory target.
    pub target: Object,
    /// The `extras` of the JavaScript that are plain values.
    pub extras: Object,
    /// The `extras` that are live things, such as a connection or a child process.
    pub held: Option<Arc<dyn Any + Send + Sync>>,
    /// Replaces the UP line with a WARN line.
    pub warn: Option<String>,
    /// A WARN line each, after it.
    pub notes: Vec<String>,
    /// The names of saved passwords that the login did not need.
    pub unused_secrets: Vec<String>,
    /// The tunnel of the target, set by the core.
    pub tunnel: Option<Arc<dyn Tunnel>>,
}

/// An `open` that failed: the text of the SKIPPED line.
pub struct OpenFailed {
    pub error: String,
    /// The name of a saved password that the server got and may have refused.
    pub gave_secret: Option<String>,
}

/// Shows an address at a reconnect; false when it could not be sent.
pub type ShowAddress = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// What a browser login needs (`ctx.login`); only the mcp kind reads it.
pub struct LoginCtx {
    pub label: Option<String>,
    pub project: Option<String>,
    pub browser: bool,
    /// The terminal of the run.
    pub terminal: Arc<dyn OwnerTerminal>,
    pub open_browser: Option<Hook>,
    /// At a reconnect: gives the address to `ksproxy reconnect`; false when it could not be sent.
    pub show_address: Option<ShowAddress>,
    /// The store of the run, where the login keeps its tokens. At a reconnect `start` gives one of its own around it, as
    /// `storeOfReconnect` of src/start.js: it is told before each use that may unlock the store (so that the command is
    /// told to wait for the passphrase), and the text of a store with no terminal to ask at says what to do.
    pub store: Arc<dyn Store>,
}

/// The context of `open`, in `start`, `reconnect` and `doctor`.
pub struct OpenCtx<'a> {
    pub env: &'a Env,
    pub session_dir: &'a str,
    pub secret_files: &'a [String],
    /// Set when `secret_files` is not complete: a kind that uses it must fail with this text.
    pub secret_files_problem: Option<&'a str>,
    /// What `prepare` made for this target.
    pub prepared: Option<&'a Value>,
    /// The values of the variables and files that `secrets` named.
    pub secrets: &'a Env,
    pub stop: Stop,
    pub say: Say,
    /// Shared: a kind that closes a connection later keeps it in `held`.
    pub ssh: Arc<dyn SshConnections>,
    /// Shared: what reads the lines of a program later keeps it for `hide`.
    pub files: Arc<dyn SecretFiles>,
    pub tunnel: Option<Arc<dyn Tunnel>>,
    pub login: Option<LoginCtx>,
    /// `ctx.onRefused`: the server refused the credential after the target opened.
    pub on_refused: Option<Hook>,
    /// The helper of the saved ssh passwords, when a login of the run has one.
    pub askpass: Option<&'a dyn Askpass>,
    /// At a reconnect: why each name of `optional_at_reconnect` was not given.
    pub missing_secrets: Option<&'a BTreeMap<String, String>>,
    pub reconnect: bool,
    /// The file of the extra CAs of the machine, when there is one (postgres, mysql).
    pub extra_ca_bundle: Option<&'a str>,
    /// `start -v` (mcp).
    pub verbose: bool,
    /// The full screen of `start` is shown (kubernetes).
    pub in_screen: bool,
}

/// The context of `perform`.
pub struct CallCtx<'a> {
    pub env: &'a Env,
    pub secrets: &'a Env,
    pub time_limit: Duration,
    /// The read limit of each stream.
    pub max_bytes: usize,
    pub stop: Stop,
    /// The call as `decide` got it.
    pub input: &'a Value,
    pub opened: &'a Opened,
}

/// The context of `probe` and of the doctor check.
pub struct CheckCtx<'a> {
    pub env: &'a Env,
    pub secrets: &'a Env,
    pub time_limit: Duration,
    pub stop: Stop,
    pub opened: &'a Opened,
    /// As in `OpenCtx`.
    pub extra_ca_bundle: Option<&'a str>,
}

/// The answer of the doctor check.
pub struct Checkup {
    pub ok: bool,
    pub detail: String,
    /// What the owner can do, said as a line of its own (postgres, mysql).
    pub way_out: Option<String>,
}

/// The context of `validate`.
pub struct ValidateCtx<'a> {
    pub reviewers: &'a Object,
    /// The ports that the entries before this one name, of every kind.
    pub seen_ports: &'a mut BTreeSet<u16>,
}

/// The context of `record`.
pub struct RecordCtx<'a> {
    pub env: &'a Env,
    /// Every selected target of this kind, the skipped ones too.
    pub selected: &'a [Object],
    pub secret_files: &'a [String],
    pub reviewed: bool,
}

/// The context of `command`.
pub struct CommandCtx<'a> {
    pub dir: &'a str,
    pub env: &'a Env,
    pub session: &'a Object,
    pub input: &'a Value,
}

/// The context of `for_check`, the part of `ksproxy check` that `open` does for a target.
pub struct ForCheckCtx<'a> {
    pub env: &'a Env,
    pub secret_files: &'a [String],
    pub secret_files_problem: Option<&'a str>,
    /// `{ host, jumps, identityFile?, options? }` of the tunnel of the target.
    pub route: Option<&'a Object>,
}

/// What `secrets(target)` names.
pub struct Secrets {
    pub env: Vec<String>,
    pub files: Vec<String>,
    /// The names of `env` that hold only a user name.
    pub users: Vec<String>,
    pub optional_at_reconnect: Vec<String>,
}

/// A file that the kind writes into the session folder.
pub struct SessionFile {
    pub name: String,
    pub text: String,
}

/// The `close` of a kind: the time limit and the name under which a test may change it.
pub struct CloseLimit {
    pub name: &'static str,
    pub limit: Duration,
}

/// How a brokered kind reaches a service through a tunnel.
pub enum TunnelWay {
    /// The kind refuses the field `tunnel`.
    None,
    /// The kind makes the connections itself over ssh streams (`tunnelTo`).
    Streams,
    /// The client is a program: the core opens a loopback listener (`tunnelListener`).
    Listener,
    /// The client runs on the last server (`tunnelRuns`).
    Runs,
}

/// A kind of target: each field of docs/KINDS.md. A function with a body is optional there; the body does what the core
/// does without it.
pub trait Kind: Send + Sync {
    // Names and the tool.

    fn names(&self) -> &'static Names;

    fn tool(&self) -> &'static Tool;

    /// `tool.definition`: the entry of `tools/list`.
    fn definition(&self) -> Value;

    /// False: the tool is never in `tools/list`.
    fn listed(&self) -> bool { ... }

    /// The line for the tool in `AGENT.md`; it holds the tool name.
    fn tool_bullet(&self) -> &'static str;

    /// What the audit entry keeps of a call that is an object; None for every other kind.
    fn audited_detail(&self, call: &Value) -> Option<Value> { ... }

    /// The text of a call in a log line, for a kind whose call is an object, from what the audit entry keeps of it; it
    /// takes any value, since the log can be edited. None for every other kind.
    fn detail_text(&self, recorded: &Object) -> Option<String> { ... }

    // Inventory and selection.

    /// The entries that `ksproxy init` writes.
    fn sample(&self) -> Vec<Object>;

    /// The entries that `ksproxy init` writes in place of `sample`, with ports that are not in `taken`.
    fn free_sample(&self, taken: &BTreeSet<u16>) -> Option<Vec<Object>> { ... }

    /// The ports on this machine that the entries listen on; None for a kind without ports. The entries of another file
    /// are not checked.
    fn ports(&self, entries: &[Object]) -> Option<Vec<i64>> { ... }

    /// The validated target, which carries `kind`. Its error starts with `place`.
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object>;

    /// The files that hold credentials, of the entries of every inventory file.
    fn secret_files(&self, entries: &[Object]) -> Vec<String> { ... }

    // A session.

    /// Cleans up what a killed run left; the lines to print.
    fn reap_stale<'a>(&'a self, socket_dir: &'a str, env: &'a Env) -> Boxed<'a, Vec<String>> { ... }

    /// Data for `open`, by target name.
    fn prepare(&self, targets: &[Object], env: &Env) -> Result<BTreeMap<String, Value>, String> { ... }

    /// Where the target leads, for the OPENING entry of the log. `extra_ca_bundle`: as `OpenCtx` has it.
    fn opening_message(&self, target: &Object, extra_ca_bundle: Option<&str>) -> String;

    /// `{ name, host, options, passwordEnv }` of a login with a saved password.
    fn password_way(&self, target: &Object) -> Option<Object> { ... }

    /// The open may start an ssh that asks on the terminal.
    fn ssh_may_ask(&self, target: &Object) -> bool { ... }

    /// What the target allows, for its UP line, in place of the count of its rules.
    fn count(&self, target: &Object, opened: &Opened, entries: Option<&[&Opened]>) -> Option<String> { ... }

    /// Always awaited to its end, never raced against `ctx.stop`: dropping a future ends its work half way. State that
    /// changes later has a lock in `held`: `perform`, `probe`, `hidden_now` and `close` run at the same time on one
    /// `Opened`. No lock is held over an await.
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>>;

    /// None: the kind holds nothing open.
    fn close_limit(&self) -> Option<CloseLimit> { ... }

    fn close<'a>(&'a self, opened: &'a Opened, env: &'a Env) -> Boxed<'a, ()> { ... }

    /// `close` passed its limit.
    fn on_close_timeout(&self, opened: &Opened) { ... }

    /// The target as written to `session.json`: `kind`, `name`, `description`, `allow` and `state` at least.
    /// The record is a copy: where `session_files` shortens what it holds (mcp), the core calls `session_files` first and
    /// then `record` again, at every write.
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object;

    fn session_files(&self, opened: &[&Opened], env: &Env) -> Vec<SessionFile> { ... }

    /// "up" or any other word. Not asked of a brokered kind.
    fn state<'a>(&'a self, session_target: &'a Object, env: &'a Env) -> Boxed<'a, String> { ... }

    /// The text of the DOWN line.
    fn down_message(&self, session_target: &Object, state: &str, opened: &Opened) -> String;

    /// The text of the UP line when the target is back.
    fn back_message(&self) -> &'static str;

    /// The one fixed, read-only check of `ksproxy doctor`, on the inventory target (`ctx.opened.target`). The trial
    /// through a tunnel calls it before `open`: `extras` and `held` are empty then.
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> { ... }

    // A call.

    /// The order of the checks in here is the behaviour. It may take long (`regex(...)` rules): async code calls it off
    /// the threads of the runtime.
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided;

    /// The one process of a call; a brokered kind has `perform` instead.
    fn command(&self, session_target: &Object, decided: &Decided, ctx: &CommandCtx<'_>) -> Result<Spawn, String> { ... }

    /// Why the words of a refused call are not sent to the reviewer.
    fn words_not_for_review(&self, argv: &[String]) -> Option<String> { ... }

    fn not_for_review(&self, argv: &[String]) -> Option<String> { ... }

    /// False: the review service refuses on what it knows itself.
    fn review_server_check(&self, entry: &Object, subject: &Object) -> bool { ... }

    /// Folders to hide in output, each with its label.
    fn scrub_dirs(&self, session_targets: &[Object]) -> Vec<(String, String)> { ... }

    fn scrub_text(&self, text: String, session_targets: &[Object]) -> String { ... }

    /// The target as `decide` needs it in `ksproxy check`; an error is the text of `DENIED:`.
    fn for_check(&self, target: &Object, ctx: &ForCheckCtx<'_>) -> Result<Object, String> { ... }

    /// More lines of `ksproxy check` for an allowed call.
    fn check_extra(&self, target: &Object, decided: &Decided) -> Vec<String> { ... }

    /// The call as the tool would get it, from the words of `ksproxy check`.
    fn check_input(&self, words: &[String]) -> Value { ... }

    /// The warnings of `start` and `check`; None: those of the allow list (`allowlist::allow_warnings`).
    fn rule_warnings(&self, target: &Object) -> Option<Vec<String>> { ... }

    /// The kind can show where the words of a call are (`wordPlaces`).
    fn has_word_places(&self) -> bool { ... }

    fn word_places(&self, input: &Value) -> Option<Places> { ... }

    // Notes.

    /// The section of `AGENT.md` for a target of the session.
    fn agent_section(&self, session_target: &Object) -> String;

    /// Fields that are added to the target in `list_targets`.
    fn list_fields(&self, session_target: &Object) -> Object { ... }

    /// How to narrow a call whose output was cut.
    fn cut_hint(&self) -> Option<&'static str> { ... }

    // Brokered kinds.

    /// Carried out inside `ksproxy start`: `perform`, and no `command` and no `state`.
    fn brokered(&self) -> bool { ... }

    /// `target` is the record, not the inventory target; the address and the like are in `ctx.opened.target`. An error is
    /// never shown: the agent and the log get the fixed text of a call that failed. What the agent may read goes into
    /// `Performed.stderr`.
    fn perform<'a>(
        &'a self,
        target: &'a Object,
        decided: &'a Decided,
        ctx: CallCtx<'a>,
    ) -> Boxed<'a, Result<Performed, String>> { ... }

    fn secrets(&self, target: &Object) -> Secrets { ... }

    /// The state for the health loop, of the record; None: the recorded state.
    fn probe<'a>(&'a self, target: &'a Object, ctx: CheckCtx<'a>) -> Boxed<'a, Option<String>> { ... }

    /// The fixed reason of a credential that the server refused after the open.
    fn refused_reason(&self, opened: &Opened) -> Option<&'static str> { ... }

    /// Texts that the kind holds now and that are hidden as the secrets are.
    fn hidden_now(&self, opened: &Opened) -> Vec<String> { ... }

    /// The forms of the secrets that are sent or shown and are no secret value as it is.
    fn hidden_forms(&self, target: &Object, secrets: &Env) -> Vec<String> { ... }

    /// The names of variables of `secrets` whose values are not hidden.
    fn shown_secrets(&self, target: &Object) -> Vec<String> { ... }

    /// Why the values of the secrets cannot be used (`valueProblem`), before anything is opened.
    fn value_problem(&self, target: &Object, secrets: &Env, tunnelled: bool) -> Option<String> { ... }

    // Tunnels.

    fn tunnel_way(&self) -> TunnelWay { ... }

    /// The address of the service, `host:port`, that the last server connects to; an error holds no secret.
    fn tunnel_to(&self, target: &Object, secrets: &Env) -> Result<String, String> { ... }

    /// An inventory error of a target with `tunnel`, known without a secret.
    fn tunnel_problem(&self, target: &Object) -> Option<String> { ... }
}

/// The list of kinds, in the order of src/kinds/index.js. Every function that reads `KINDS` there takes it; `ksp_kinds::all()` makes it.
pub struct Kinds(pub Vec<Arc<dyn Kind>>);

/// The shared ssh connections (`openMaster`, `closeMaster`, `checkMaster` of src/kinds/ssh/master.js): written by the
/// part ssh, used by kubernetes. A kind with a tunnel takes `ctx.tunnel` in its place.
pub trait SshConnections: Send + Sync {
    fn open_master<'a>(&'a self, open: MasterOpen<'a>, env: &'a Env) -> Boxed<'a, Result<Master, OpenFailed>>;
    fn close_master<'a>(&'a self, socket: &'a str, host: &'a str, pid: Option<i32>, env: &'a Env) -> Boxed<'a, ()>;
    /// Whether the connection still answers.
    fn check_master<'a>(&'a self, socket: &'a str, host: &'a str, env: &'a Env) -> Boxed<'a, bool>;
}

/// Takes a text and gives it with each path of a private file hidden (`privateFiles.hide`).
pub type Hide = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// What `open_master` opens.
pub struct MasterOpen<'a> {
    pub socket: &'a str,
    pub host: &'a str,
    /// More words of ssh, such as `-L`.
    pub extra: &'a [String],
    pub identity_file: Option<&'a str>,
    pub options: &'a [String],
    pub stop: Option<Stop>,
    /// ssh may ask no question (a reconnect).
    pub batch: bool,
    /// A login with a saved password, through the helper (`savedPasswordLogin`).
    pub login: Option<PasswordLogin<'a>>,
    /// `privateFiles.hide`: for each text that may hold the path of a private key.
    /// What reads the lines of ssh lives as long as the connection and calls it for every line.
    pub hide: Hide,
}

/// The saved password of one login.
pub struct PasswordLogin<'a> {
    pub askpass: &'a dyn Askpass,
    /// `{ name, host, options, passwordEnv }`.
    pub way: &'a Object,
    pub value: &'a str,
    /// The other questions of ssh cannot be asked.
    pub reconnect: bool,
}

/// A shared connection that opened.
pub struct Master {
    /// For `close_master`; None when ssh does not say it.
    pub pid: Option<i32>,
    /// The names of saved passwords that the login did not need.
    pub unused_secrets: Vec<String>,
}

/// The private files of a session, of a secret that is a whole file (`secretFiles` of src/secret-file.js): written by the
/// part secrets. What a word of a command may not reach is `file_limits`, not this.
pub trait SecretFiles: Send + Sync {
    /// Writes the file of a key of a target and gives its path; a kubeconfig is checked with kubectl first.
    fn place<'a>(&'a self, file: PlaceFile<'a>) -> Boxed<'a, Result<String, String>>;
    /// The text with `[secret NAME]` in place of each private path that this object made.
    fn hide(&self, text: &str) -> String;
    /// `removeTarget`: removes each private file of a target, once it is closed or did not open; false when one stayed.
    fn remove_target(&self, target: &str) -> bool;
    /// The paths that this object made.
    fn paths(&self) -> Vec<String>;
}

/// What `place` writes.
pub struct PlaceFile<'a> {
    /// The name of the target.
    pub target: &'a str,
    /// "kubeconfig", "identityFile", "clientConfig" or "tunnel.identityFile".
    pub key: &'a str,
    /// The reference of the source, not the value.
    pub value: &'a str,
    pub secrets: &'a Env,
    pub stop: Option<Stop>,
}

/// The way from `ksproxy mcp` to the running session (`askCall` of src/broker.js, `askReview` of src/review.js):
/// written by the part wire, used by the part agent. Neither fails: what went wrong is the answer.
pub trait SessionLink: Send + Sync {
    /// **Always await it to its end:** never race it, never drop it. A call that is dropped before its GO is run by nobody
    /// and written in no log. To end the wait, use `CallOptions::leave`.
    fn call<'a>(
        &'a self,
        socket: &'a str,
        request: &'a Value,
        wait: Duration,
        options: CallOptions<'a>,
    ) -> Boxed<'a, CallAnswer>;

    /// Asks the reviewer; `wait` is `REVIEW_WAIT` where the caller has no other. `leave` ends it as that of a call,
    /// without an approval.
    fn review<'a>(
        &'a self,
        socket: &'a str,
        subject: &'a Value,
        wait: Duration,
        leave: Option<Stop>,
    ) -> Boxed<'a, Reviewed>;
}

/// What a review gave. Only `Approved` lets a call run.
pub enum Reviewed {
    Approved {
        certainty: Certainty,
        reason: String,
    },
    /// Refused, or no review could be had.
    Not {
        short: String,
    },
}

/// How sure the reviewer is of an approval.
pub enum Certainty {
    Sure,
    Likely,
}

/// The options of one call.
pub struct CallOptions<'a> {
    /// The word of the kind, for a refusal; None for a request that names no target.
    pub word: Option<&'a str>,
    /// The session acknowledges a call (`session.json` says `callGo`).
    pub acks: bool,
    /// Of a caller that is about to end: it ends the wait at once, as a session that does not answer. True already:
    /// nothing is sent. Wait for it with `stopped`: a sender that is gone is no stop.
    pub leave: Option<Stop>,
}

/// The terminal of the owner (`makeTerminal` of src/terminal.js): written by the part secrets, used by ssh, mcpkind,
/// secrets and start. Every question is asked in a `Turn`; `exclusive(fn, { line: true })` of the opening line is the
/// supertrait `opening_line::Exclusive`.
pub trait OwnerTerminal: Exclusive {
    /// Whether it can ask: it is a terminal.
    fn can_ask(&self) -> bool;

    /// `terminal.exclusive`: waits for its turn, one at a time and in the order of the calls. The turn ends when it is
    /// dropped. `hidden`: a block of hidden questions, which owns raw mode from its first question to its end, so that
    /// nothing typed between two questions is echoed.
    fn exclusive(&self, hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>>;

    /// `terminal.exclusive(() => terminal.ask(prompt, { stop }))`: one hidden question.
    fn ask_alone<'a>(&'a self, prompt: &'a str, stop: Stop) -> Boxed<'a, Typed> { ... }

    /// A line on the terminal, outside a turn.
    fn note(&self, text: &str);

    /// `ctrlCCancels`: runs `work`, and while it runs a question that it asks ends as cancelled at Ctrl-C, without
    /// SIGINT, and when `stop` turns true. It counts only for what `work` itself asks, not for a task that it spawns.
    /// `before_block` is called once before each block of hidden questions of `work` takes the input.
    fn ctrl_c_cancels<'a>(
        &'a self,
        stop: Option<Stop>,
        before_block: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()>;

    /// Ends a question in progress; from then on a question writes no prompt and gives `Cancelled`.
    fn stop(&self);

    /// Whether `stop` was called.
    fn stopped(&self) -> bool;
}

/// One turn at the terminal. Its end is its drop: raw mode goes off then.
pub trait Turn: Send {
    /// A hidden question. `stop` ends it as cancelled.
    fn ask<'a>(&'a mut self, prompt: &'a str, stop: Option<Stop>) -> Boxed<'a, Typed>;

    /// A line on the terminal; nothing once the block was ended by a stop.
    fn note(&mut self, text: &str);

    /// A stop (of the terminal or of `ctrl_c_cancels`) ended the block: `exclusive` of the JavaScript throws
    /// `QUESTIONS_STOPPED` then.
    fn ended(&self) -> bool;
}

/// What was typed at a question. The text can be a password: `Debug` hides it.
pub enum Typed {
    Text(String),
    /// Ctrl-C, the end of input or a stop.
    Cancelled,
    /// Past the limit of the value.
    TooLong,
}

/// The helper of the saved ssh passwords (`ctx.askpass`): `askpassServer` of src/kinds/ssh/askpass.js and `loginMemory`
/// of src/start.js. `way` is `{ name, host, options, passwordEnv }`.
pub trait Askpass: Send + Sync {
    /// One login. `ask_owner`: the other questions of ssh go to the terminal; false at a reconnect.
    fn login(&self, target: &str, name: &str, value: &str, ask_owner: bool) -> Result<Box<dyn AskLogin>, String>;
    /// Why a target with a saved password is not tried.
    fn problem(&self, way: &Object, reconnect: bool) -> Option<String>;
    fn worked(&self, way: &Object);
    fn failed(&self, way: &Object);
}

/// The login of one ssh.
pub trait AskLogin: Send + Sync {
    /// The name of the secret.
    fn name(&self) -> &str;
    /// The program file of the helper.
    fn program(&self) -> &str;
    /// The environment of the one ssh.
    fn env(&self) -> &Env;
    fn started(&self, pid: u32);
    /// Turns true when the login ends the ssh.
    fn stop(&self) -> Stop;
    fn result(&self) -> AskResult;
    /// A question waits for its answer, as one in the terminal.
    fn question_open(&self) -> bool;
    fn end(&self);
}

/// What a login did: whether the password was asked and given, and why it failed.
pub struct AskResult {
    pub asked: bool,
    pub given: bool,
    pub error: Option<String>,
}

/// The tunnel of an open target (`ctx.tunnel`, `opened.tunnel`). Each way of `TunnelWay` has its own functions.
pub trait Tunnel: Send + Sync {
    /// Listener: the loopback host and port, and the name of the port forward when one is used.
    fn address(&self) -> Option<(String, u16, Option<String>)> { ... }

    /// Listener: the listener accepts while the guard lives.
    fn hold(&self) -> Option<Box<dyn Any + Send>> { ... }

    /// Streams: one new stream to the service.
    fn connect(&self) -> Boxed<'_, Result<Box<dyn Duplex>, String>> { ... }

    /// Runs: `words` on the last server, with `input` on its standard input.
    fn run<'a>(
        &'a self,
        words: &'a [String],
        input: &'a [u8],
        time_limit: Duration,
        max_bytes: usize,
        stop: Stop,
    ) -> Boxed<'a, Result<Performed, String>> { ... }
}

/// A stream both ways: a socket, or a stream over a shared ssh connection.
pub trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stand_ins::{EchoKind, kinds};
    use serde_json::json;

    fn object(value: Value) -> Object { ... }

    struct NoAskpass;

    impl Askpass for NoAskpass {
        fn login(&self, _: &str, _: &str, _: &str, _: bool) -> Result<Box<dyn AskLogin>, String> {
            Err("none".into())
        }
        fn problem(&self, _: &Object, _: bool) -> Option<String> {
            None
        }
        fn worked(&self, _: &Object) {}
        fn failed(&self, _: &Object) {}
    }

    #[test]
    fn a_pipe_is_a_duplex() { ... }

    // test/kinds-contract.test.js with test/fixtures/kind-echo.js: the list and what the core does without a field
    #[test]
    fn a_kind_is_found_and_counted() { ... }

    // src/tools.js: the decision after a review
    #[test]
    fn a_reviewed_call_keeps_the_words_and_the_prefix() { ... }

    // The order of the keys of the JavaScript, which the recorded answers are compared in.
    #[test]
    fn a_decision_is_written_as_the_javascript_writes_it() { ... }

    // A stop that is there already ends a wait at once; a sender that is gone is no stop.
    #[tokio::test]
    async fn a_wait_ends_only_for_a_stop() {
        let soon = |stop: Stop| tokio::time::timeout(Duration::from_millis(50), stopped(stop));
        let (send, stop) = watch::channel(true);
        assert!(soon(stop.clone()).await.is_ok());
        drop(send);
        assert!(soon(stop).await.is_ok());
        let (send, stop) = watch::channel(false);
        assert!(soon(stop.clone()).await.is_err());
        drop(send);
        assert!(soon(stop).await.is_err());
        let (send, stop) = watch::channel(false);
        let wait = tokio::spawn(stopped(stop));
        send.send(true).unwrap();
        wait.await.unwrap();
    }

    #[test]
    fn no_debug_text_holds_a_secret() { ... }

    // What the core gets from a kind, a tunnel and a list of kinds that have none of the optional fields.
    #[tokio::test]
    async fn the_defaults_of_a_kind_and_of_a_tunnel() {
        let list = kinds();
        let kind = list.by_key("ssh").unwrap();
        assert!(list.shared("ssh").is_some() && list.shared("none").is_none() && list.by_tool("ssh_exec").is_some());
        let (target, env, value) = (Object::new(), Env::default(), Value::Null);
        let opened = Opened::default();
        let decided = kind.decide(&target, &value, &env);
        assert!(!decided.is_allowed() && kind.listed());
        assert!(kind.audited_detail(&value).is_none() && kind.detail_text(&target).is_none());
        assert!(kind.free_sample(&BTreeSet::new()).is_none() && kind.ports(&[]).is_none());
        assert!(kind.secret_files(&[]).is_empty() && kind.reap_stale("/nowhere", &env).await.is_empty());
        assert!(kind.prepare(&[], &env).unwrap().is_empty());
        assert!(kind.password_way(&target).is_none() && !kind.ssh_may_ask(&target));
        assert!(kind.count(&target, &opened, None).is_none() && kind.close_limit().is_none());
        kind.close(&opened, &env).await;
        kind.on_close_timeout(&opened);
        assert!(kind.session_files(&[], &env).is_empty());
        assert_eq!(kind.state(&target, &env).await, "up");
        let (_send, stop) = watch::channel(false);
        let check = || CheckCtx {
            env: &env,
            secrets: &env,
            time_limit: Duration::ZERO,
            stop: stop.clone(),
            opened: &opened,
            extra_ca_bundle: None,
        };
        let said = kind.doctor(check()).await;
        assert_eq!((said.ok, said.detail.as_str(), said.way_out), (true, "opened", None));
        assert_eq!(kind.probe(&target, check()).await, None);
        let ctx = CommandCtx {
            dir: "/nowhere",
            env: &env,
            session: &target,
            input: &value,
        };
        assert!(kind.command(&target, &decided, &ctx).is_err());
        assert!(kind.words_not_for_review(&[]).is_none() && kind.not_for_review(&[]).is_none());
        assert!(kind.review_server_check(&target, &target) && kind.scrub_dirs(&[]).is_empty());
        assert_eq!(kind.scrub_text("x".into(), &[]), "x");
        let ctx = ForCheckCtx {
            env: &env,
            secret_files: &[],
            secret_files_problem: None,
            route: None,
        };
        assert_eq!(kind.for_check(&target, &ctx), Ok(Object::new()));
        assert!(kind.check_extra(&target, &decided).is_empty() && kind.rule_warnings(&target).is_none());
        let kube = list.by_key("kubernetes").unwrap();
        assert_eq!(kube.check_input(&["get".into(), "pods".into()]), json!(["get", "pods"]));
        assert!(!kind.has_word_places() && kind.word_places(&value).is_none());
        assert!(kind.list_fields(&target).is_empty() && kind.cut_hint().is_none() && !kind.brokered());
        let call = CallCtx {
            env: &env,
            secrets: &env,
            time_limit: Duration::ZERO,
            max_bytes: 0,
            stop: stop.clone(),
            input: &value,
            opened: &opened,
        };
        assert!(kind.perform(&target, &decided, call).await.is_err());
        assert_eq!(kind.secrets(&target), Secrets::default());
        assert!(kind.refused_reason(&opened).is_none() && kind.hidden_now(&opened).is_empty());
        assert!(kind.hidden_forms(&target, &env).is_empty() && kind.shown_secrets(&target).is_empty());
        assert!(kind.value_problem(&target, &env, false).is_none());
        assert_eq!(kind.tunnel_way(), TunnelWay::None);
        assert!(kind.tunnel_to(&target, &env).is_err() && kind.tunnel_problem(&target).is_none());

        struct NoTunnel;
        impl Tunnel for NoTunnel {}
        assert!(NoTunnel.address().is_none() && NoTunnel.hold().is_none());
        assert!(NoTunnel.connect().await.is_err());
        assert!(NoTunnel.run(&[], &[], Duration::ZERO, 0, stop).await.is_err());

        assert_eq!(OpenFailed::from("x".to_owned()).gave_secret, None);
        let say: Say = Arc::new(|_, _| {});
        let ssh = Arc::new(crate::stand_ins::StandInSsh::default());
        let files = Arc::new(crate::stand_ins::StandInFiles::default());
        let (_send, stop) = watch::channel(false);
        let open = OpenCtx {
            env: &env,
            session_dir: "/run/x",
            secret_files: &[],
            secret_files_problem: None,
            prepared: None,
            secrets: &env,
            stop,
            say,
            ssh,
            files,
            tunnel: None,
            login: None,
            on_refused: None,
            askpass: None,
            missing_secrets: None,
            reconnect: true,
            extra_ca_bundle: None,
            verbose: false,
            in_screen: false,
        };
        assert!(format!("{open:?}").contains("/run/x"));
        assert!(kind.open(&target, open).await.is_ok());
    }
}

/// How long a review is waited for.
pub const REVIEW_WAIT: Duration = Duration::from_millis(70_000);

/// Ends when `stop` turns true, at once when it is true already; never for a sender that is gone.
pub async fn stopped(stop: Stop);

/// The text of the error of a block of questions that a stop ended.
pub const QUESTIONS_STOPPED: &str = "the questions were stopped";
```

The rules' answer and errors, in `allowlist` (`markedWith` of the JavaScript is the `trace` field with `allowlist::trace_when_marking`):

```rust
/// The allow list of a target: everything, or the calls that a rule matches.
pub enum Allow {
    Any,
    Rules(Vec<String>),
}

/// A refused call. `unmatched`: no rule matched, so a reviewer may be asked. `blocked`: a rule of the block list matched.
/// `needs`: what the owner can set so that it is allowed.
pub struct Refused {
    pub reason: String,
    pub short: String,
    pub unmatched: bool,
    pub blocked: bool,
    pub needs: Option<String>,
    pub trace: Option<Trace>,
}

/// The answer to a call, with a trace when it was made while marking is on (`marked`).
pub enum Decision {
    Allowed { rule: String, trace: Option<Trace> },
    Refused(Refused),
}

/// A refusal of a reader. `at`, when given, is the place in the text, in UTF-16 units, of the character it refuses.
pub struct AllowError {
    pub message: String,
    pub short: String,
    pub at: Option<usize>,
}

/// A refusal of a check. `needs` says what the owner can set so that the call is allowed. `at` holds the indexes of the
/// words it refuses and `character` the place of the refused character in the first of them, only while decisions are
/// marked.
pub struct Refusal {
    pub reason: String,
    pub short: String,
    pub needs: Option<String>,
    pub at: Option<Vec<usize>>,
    pub character: Option<usize>,
}

// In `checks`:
/// An error of the inventory, with its whole text.
pub struct InventoryError(pub String);

/// What a check gives.
pub type Checked<T> = Result<T, InventoryError>;
```

`stand_ins` has for the tests of one part: `kinds()` (the 14 kinds with their real names, tools and log texts, and nothing else: each other function says as little as it can, and `local` is not the whole kind), `EchoKind`, `StandInSsh`, `StandInFiles`, `StandInLink`, `StandInTerminal::new(answers)`.

**The owner's terminal** (`OwnerTerminal`): ask in a turn (`let mut turn = terminal.exclusive(true).await; turn.ask(prompt, stop).await; turn.note(text);`), one question alone with `ask_alone`. A turn ends when it is dropped, so keep it only as long as the block of questions. `turn.ended()` after a question tells a stop from a Ctrl-C.

## The tests of a part

- **Recorded answers:** `answers::check("kinds.local.index", "default.decide", |args| ...)` (`check_marked` for a function with marked calls). The port gives the value of the JavaScript, compared as written text, so the order of the keys counts.
- **A decision** of `Kind::decide`: compare `decided.to_json()`. Its order is that of `{ ...decision, argv, notReviewed }`; an allowed one has `trace` last, as ssh and local build it. A kind that spreads an allowed decision of the rules has `trace` before `argv` in a marked call: move it.
- **A known difference** in an answer: a text "took longer than 400 ms" is made Node's with `answers::in_node_words`. Use it on our own answer only, never on the recorded one: the other way round it would hide a wrong number. A call that Node gives up on and Rust answers is named in the test, with what Rust gives (`allowlist::tests` does so). No other difference is changed in a test: it goes into `DIFFERENCES.md` or it is a fault.
- **A recorded call without `env`** used `process.env` of the recording: give `Env::default()`. Where the answer depends on a variable that is not recorded, write a test of your own.
- **HOME** of the process cannot be changed in a test, and `~/` is read from it (`paths::home_dir`, as `os.homedir()`), not from the `Env` of a call: build what you expect from `paths::home_dir()`.
- **An async function** of the trait: `#[tokio::test]` (`tokio` is a dependency of each part).
- **Random tests** go in `tests/` with their data as `.gz` (`flate2` is a dev-dependency of each part), as `crates/base/tests/rules_random.rs` does.
- **Broken targets:** every kind makes a random test of `decide`, `record` and the rest with targets made from raw JSON: each field missing, and of each wrong type. None may allow what a whole target refuses.

- **What `ksp-base` tests already** (the shared functions of `folder.js`, `checks.js`, `allowlist.js`, the engines and so on): read [CASES.md](crates/base/CASES.md), [CASES-engines.md](crates/base/CASES-engines.md) and [CASES-rules.md](crates/base/CASES-rules.md) before you write a case again.
- **The calls of the JavaScript tests, played again:** `crates/local/tests/cases/record.sh` records every call that a JavaScript test makes to its kind, with its folder, into `calls.jsonl`, and `crates/local/tests/replay.rs` plays it again. It is the way for every kind. It comes with the branch `rust-local`; until that is merged: `git show origin/rust-local:rust/crates/local/tests/cases/record.sh`.
- **Coverage** with what rustup has (no `cargo-llvm-cov` here), from `rust/`, with `PART` the part. Programs that a test starts without the environment leave `default_*.profraw` files; the last line removes them.

```bash
rustup component add llvm-tools-preview
export CARGO_TARGET_DIR=/var/tmp/ksp-cov RUSTFLAGS="-C instrument-coverage" LLVM_PROFILE_FILE="/var/tmp/ksp-cov/raw/%p-%m.profraw"
cargo test -p ksp-PART
B=$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin
$B/llvm-profdata merge -sparse /var/tmp/ksp-cov/raw/*.profraw -o /var/tmp/ksp-cov/all.profdata
objects=$(cargo test -p ksp-PART --no-run --message-format=json | grep -o '"executable":"[^"]*"' | cut -d'"' -f4 | sed 's/^/-object /')
$B/llvm-cov report $objects -instr-profile=/var/tmp/ksp-cov/all.profdata -ignore-filename-regex='vendor/|\.cargo|/rustc/|/tests|crates/base/'
rm -f crates/*/default_*.profraw default_*.profraw
```

## What the shared functions do with a broken target

A target of a session file can have been edited. These follow Node:

- `block::read_block`: no list, no rules; a rule that is no text, an error.
- `allowlist::Allow::read`: anything but "any" and a list of texts, an error: allow nothing then.
- `local_folder`: `paths` that is no list restricts nothing, `protect` and `protected` that are no list protect nothing more, an entry that is no text is skipped. `local_folder_problem` refuses `""`, which a kind gives for a target without `cwd`.
- Where `decide` of Node **throws**, `Decided` has no error form: refuse, with the text of the error as the reason and the short text. This is the rule for every kind.

Arguments beyond the obvious ones:

- `local_folder::value_problem(.., secret_names)`: false leaves out the last check, of names that usually hold secrets; a word that a regex rule writes out is checked so.
- `allowlist::plain_words_refusal(words, named)`: `named[i]` true leaves word `i` out of the check of plain characters; a `named` that is shorter names none of the rest.

## Types that a part reads

```rust
// ksp_base::answers. Thrown: from a String or a &str (an error without a short text), or `Thrown::with_short`.
/// What a port gives where the JavaScript throws: `message` and `short` of the error.
pub struct Thrown {
    pub message: String,
    pub short: Option<String>,
}

// ksp_base::local_folder
/// Why something is refused.
pub struct Problem {
    pub reason: String,
    pub short: String,
}

/// What one decision needs about the target, worked out once: its real folder, its protected locations and its protect
/// entries.
pub struct LocalScope {
    pub platform: String,
    pub cwd_real: Option<String>,
    pub protected_list: Vec<String>,
    pub guarded: Vec<String>,
    checked: HashMap<String, Option<Problem>>,
}

// ksp_base::spans
/// A word: where it starts in the logged text, its length, and how many of its units the logged text keeps as they are.
pub struct WordPlace {
    pub at: usize,
    pub length: usize,
    pub kept: usize,
}

/// The logged text of a call with the places of its words. `raw_kept`: how many units of the text that a reader read the
/// log keeps, None when it keeps none as they are.
pub struct Places {
    pub text: String,
    pub words: Vec<WordPlace>,
    pub raw_kept: Option<usize>,
}

// ksp_base::allowlist
/// A place that a decision stands on, in UTF-16 units.
pub enum Mark {
    /// In the words joined by single spaces: from and to, the role, and the number of the group for the role `group`.
    Words {
        from: usize,
        to: usize,
        role: &'static str,
        group: Option<usize>,
    },
    /// One character of the text that a reader read.
    Text { at: usize, role: &'static str },
}

/// What decided: `allow`, `block`, `any`, `programs`, `none`, `check` or `reader`; the index of the rule in its list; and
/// the marks.
pub struct Trace {
    pub by: &'static str,
    pub at: Option<usize>,
    pub marks: Vec<Mark>,
}
```

`Env` is read as a `BTreeMap<String, String>` (`Deref`, `DerefMut`), collects from pairs, and has `from_process`, `with_state_folder` and `state_folder`; its `Debug` hides the values.

## Streams of a route

`traits::RouteStream` is a stream to a service, over ssh or through a cluster; its `handle()` gives the `Arc<dyn StreamEnd>` that stays with the owner when the stream is given away (`destroy`, `exited`, `closed`, `broken`). `ksp-ssh` and `ksp-kube` implement both, and the listener of `tunnel.js` takes a `RouteStream`.

```rust
pub trait RouteStream: Duplex {
    fn handle(&self) -> Arc<dyn StreamEnd>;
}

pub trait StreamEnd: Send + Sync {
    fn destroy(&self);
    fn exited(&self) -> Boxed<'_, Option<String>>;
    fn closed(&self) -> Boxed<'_, ()>;
    fn broken(&self) -> Boxed<'_, ()>;
}
```

`traits::fetch_private(files, target, key, value, lookup, stop)` is `fetchPrivate` of src/secret-file.js.

## The secret store

`traits::Store` is what the sources of secrets and the browser login see of the store: `read`, `write`, `item_path` (`StoreRead::{Missing, Value { value, written }, Failed { error, damaged }}`). `ksp-secrets` implements it for `VaultAccess`; a reconnect may put its own `Store` around the `VaultAccess`. `list`, `remove` and `names_if_open` stay on `VaultAccess`, for commands and start. A browser login gets it as `ctx.login.store`; `stand_ins::StandInStore` keeps one in memory for tests.

`ksp_secrets::terminal::spawn_within(work) -> JoinHandle` is `tokio::spawn` for a task that is begun inside an open and can ask a question or reach the store: it takes the scope of `ctrl_c_cancels` along, as the AsyncLocalStorage of Node does; a plain spawn loses it.

The scope of `ctrl_c_cancels` is one for every terminal of the process. A terminal that asks its questions itself (the screen) takes it from the same place:

```rust
// What `ctrl_c_cancels` of `Terminal` does: `work` in a scope of this stop and hook, while it runs.
pub fn within_cancel_scope<'a>(stop: Option<Stop>, before_block: Option<Arc<dyn Fn() + Send + Sync>>, work: Boxed<'a, ()>) -> Boxed<'a, ()>;
// The live scope of the caller: None outside one, and once its work is over (also in a task of `spawn_within`).
pub fn cancel_scope() -> Option<CancelScope>;
impl CancelScope {
    pub fn stop(&self) -> Option<Stop>;
    pub fn tell_before_block(&self); // calls `before_block`, the first time only
}
```

`Terminal` calls `before_block` itself before each block of hidden questions, as Node's terminal does; `tell_before_block` is for the screen, which tells once for the scope, at its first question.

```rust
pub trait Store: Send + Sync {
    fn read<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, StoreRead>;
    fn write<'a>(&'a self, kind: &'a str, name: &'a str, value: &'a Value) -> Boxed<'a, Result<(), String>>;
    fn item_path<'a>(&'a self, kind: &'a str, name: &'a str) -> Boxed<'a, Result<String, String>>;
}
```

- `ksp_secrets::secret_sources::SecretSources::forget_held(&self)`: forgets the values of the variables (`Sources::held`); `start` calls it once its targets are open, then `clear`.

## `fetch`

`ksp_base::http::{Fetch, NodeFetch, FetchRequest, Reply, Chunks, FetchError, header_of}` is `fetch` of Node for the MCP transport, the logins and the reviewer's model: one request, the reply's status and headers, the body piece by piece.

```rust
pub struct FetchRequest<'a> {
    pub method: &'a str,
    pub url: &'a str,
    /// The names in lower case, each once.
    pub headers: &'a [(String, String)],
    pub body: Option<&'a [u8]>,
}
pub struct Reply { pub status: u16, pub headers: Vec<(String, String)>, pub body: Box<dyn Chunks> }
pub trait Chunks: Send { fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>>; }
pub struct FetchError { pub reason: Option<&'static str> }
pub trait Fetch: Send + Sync { fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>>; }
```

- The caller sets `content-type` itself: `fetch` of Node adds it for some kinds of body, and here the body is bytes.
- A redirect (3xx) is given as it is; nothing follows it.
- There is no time limit: drop the future, or the `Reply`, and its connection is closed. No task is spawned.
- `Reply::header(name)` and `header_of(headers, name)` are `headers.get(name)`.

## The picker (`ksp-inventory`, `select`)

```rust
pub trait Source: Send { fn next(&mut self) -> Boxed<'_, Option<std::io::Result<Vec<u8>>>>; }
impl Chunks { pub fn from_source(source: Box<dyn Source>) -> Chunks; }
impl From<tokio::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>> for Chunks
```

- The program has one reader of the terminal for the picker, the questions and the screen: it gives the picker a `Source` of it. `next` is called only when the picker takes the piece, and is cancel safe: a future dropped before it is ready has taken nothing. None is the end of the input.
- The source is dropped by the drop of `Chunks`, and by `raw_checkbox` as it ends, before raw mode is taken back.

## The requests of a server (`ksp-wire`, `http`)

The parser of the network listener, for the page server too: the requests of one connection, byte by byte as the parser of Node 24 reads them.

```rust
pub struct Parser;  // Clone
impl Parser {
    pub fn new() -> Parser;                                             // the limits of the listener: 16 KiB, 1000 headers
    pub fn with_limits(head_bytes: usize, headers: usize) -> Parser;    // maxHeaderSize and maxHeadersCount of a server of Node
    pub fn at_rest(&self) -> bool;                                      // no request has begun
    pub fn next(&mut self, input: &[u8]) -> Result<(usize, Option<Part>), Bad>;  // the bytes used, and the part that they end
    pub fn look_ahead(&self, input: &[u8]) -> Result<(), Bad>;          // what came with the end of a request
}
pub enum Part { Head(Box<Head>), Data(usize), End }   // Data: the last bytes that were used are of the body
pub enum Bad { Request, Extensions, Head }            // status(): 400, 413, 431
pub enum Expect { Nothing, Continue, Other }
pub struct Head { pub method, url: String, pub host, authorization, content_type, origin: Option<String>,
                  pub content_length: Option<u64>, pub keep_alive: bool }     // no Debug: it holds a token
impl Head { pub fn expect(&self) -> Expect; }
```

- The page server takes `Parser::with_limits(8192, 50)`. The address, the names and the values of the headers must stay under `head_bytes`. A request with more headers than `headers` is refused, as Node 24.24 refuses it: none is dropped. The trailers are held to both.
- Of `Host`, `Authorization` and `Content-Type` the first counts. `origin` and `Expect` hold every value, joined with ", ", as `req.headers` of Node does: two `Origin` headers match no allowed origin.
- What Node does after its parser is the server's: a request of HTTP/1.1 without a `Host` gets 400, and `src/web/server.js` answers every error of the parser with 400, not with `status()`, by its `clientError` handler.

## Not there yet

- **The inventory for `mcp.js`** (part agent): a part does not call another, so the program hands it `load_inventory: &(dyn Fn(&str) -> Result<Object, checks::InventoryError> + Send + Sync)` (`loadInventory(file)` of the part inventory), as `listen` gets `handleMessage`.
- **`projects`:** `ksp-base` has what only reads folders (lines 1 to 95 of src/projects.js). The rest, what the other inventory files keep from a command (`otherInventories`, `everySecretFile`, `usedPorts`, `portTaken`), stays with the part inventory.
- The tunnel engine and the port forwards of a cluster are not behind a trait of their own: `ssh` has the engine, `start` builds `ctx.tunnel` with it.

## ksp-base

In code, `ksp_base::`. Also `Env` (the variables as a map, and the state folder of a run in a field of its own) and `Object` (a JSON object that keeps the order of its keys).

### `js`

What JavaScript does with text, numbers and objects, that Rust does otherwise.

- `fn len(text: &str) -> usize`: `text.length`.
- `fn slice(text: &str, start: i64, end: Option<i64>) -> String`: `text.slice(start, end)`, in UTF-16 units.
- `fn is_space(c: char) -> bool`: `\s` of a regular expression, and what `trim` takes away.
- `fn is_word(c: char) -> bool`: `\w` without the flags `u` and `i`.
- `fn is_digit(c: char) -> bool`: `\d`.
- `fn trim(text: &str) -> &str`: `text.trim()`.
- `fn trim_start(text: &str) -> &str`: `text.trimStart()`.
- `fn trim_end(text: &str) -> &str`: `text.trimEnd()`.
- `fn lower(text: &str) -> String`: `toLowerCase()`.
- `fn upper(text: &str) -> String`: `toUpperCase()`.
- `fn number_text(number: f64) -> String`: `String(number)`: how JavaScript and its JSON print a number.
- `fn to_fixed1(number: f64) -> String`: `number.toFixed(1)` for a number from 0 to below 1e6.
- `fn object_order(object: Map<String, Value>) -> Map<String, Value>`: The object with its keys in the order that JavaScript gives: first the keys that are array indexes, by their number, then the others as they were put in.
- `struct NotJson`: A text that is no JSON that ksproxy reads.
- `fn parse_lossy(text: &str) -> Result<Value, NotJson>`: `parse`, with half a surrogate pair read as U+FFFD: for a file of ksproxy itself that must be read although JavaScript wrote such a text into it (the session).
- `fn parse(text: &str) -> Result<Value, NotJson>`: `JSON.parse(text)`.
- `fn number(number: f64) -> Value`: A number as `parse` gives it, for one that is made here.
- `struct Units`: A text as JavaScript holds it, in UTF-16 units, for code that reads it unit by unit.
- `fn Units::new(text: &str) -> Self`: The value with nothing set, or made from what is given.
- `fn Units::len(&self) -> usize`: `length`: the number of units.
- `fn Units::is_empty(&self) -> bool`: Whether there is no unit.
- `fn Units::at(&self, index: usize) -> Option<u16>`: The unit at the index.
- `fn Units::slice(&self, start: usize, end: usize) -> &[u16]`: The units from `start` to `end`, both clamped.
- `fn Units::text(&self, start: usize, end: usize) -> String`: The units from `start` to `end` as text; half of a pair becomes U+FFFD.
- `fn Units::index_of(&self, needle: &str, from: usize) -> Option<usize>`: `text.indexOf(needle, from)`.
- `fn split_space(text: &str) -> Vec<&str>`: `text.split(/\s+/)`: with an empty piece for white space at the start or the end.
- `fn pad_start(text: &str, width: usize, fill: &str) -> String`: `text.padStart(width, fill)`, the width in UTF-16 units.
- `fn pad_end(text: &str, width: usize, fill: &str) -> String`: `text.padEnd(width, fill)`.
- `fn compare_units(a: &str, b: &str) -> Ordering`: The order of `sort()` without a function: by UTF-16 units, so U+FF01 comes after an emoji.
- `fn ascii_upper(text: &str) -> String`: Upper case for the ASCII letters only, as `replace(/[a-z]/g, ...)`.
- `fn is_nonspacing_mark(c: char) -> bool`: `\p{Mn}`.
- `fn is_enclosing_mark(c: char) -> bool`: `\p{Me}`.
- `fn stringify(value: &Value) -> String`: `JSON.stringify(value)`: numbers as JavaScript prints them, keys in its order.
- `fn stringify_pretty(value: &Value) -> String`: `JSON.stringify(value, null, 2)`.
- `fn base64_encode(bytes: &[u8]) -> String`: `buffer.toString('base64')`.
- `fn base64_decode(text: &str) -> Vec<u8>`: `Buffer.from(text, 'base64')`: it reads up to the first "=", passes over every sign that is none of base64 (both alphabets), and leaves out a last group of one sign.
- `fn is_base64(text: &str) -> bool`: Whether the text is base64 as Node writes it (`isBase64` of src/vault.js): decoded and written again, it is the same.
- `fn encode_uri_component(text: &str) -> String`: `encodeURIComponent`.
- `fn encode_form(text: &str) -> String`: The text as `URLSearchParams` writes a name or a value: form text, a space being `+`.
- `fn to_text(value: &Value) -> String`: `String(value)`.
- `fn is_truthy(value: &Value) -> bool`: Whether JavaScript takes the value as true.

### `js::path`

`path` of Node on a POSIX system.

- `fn join(parts: &[&str]) -> String`: `path.join(...parts)`.
- `fn normalize(path: &str) -> String`: `path.normalize(path)`.
- `fn dirname(path: &str) -> String`: `path.dirname(path)`.
- `fn basename(path: &str, ext: Option<&str>) -> String`: `path.basename(path, ext)`.
- `fn extname(path: &str) -> String`: `path.extname(path)`.
- `fn is_absolute(path: &str) -> bool`: Whether the path starts at the root.
- `fn resolve_in(cwd: &str, parts: &[&str]) -> String`: `path.resolve(...parts)` in the folder `cwd`.
- `fn resolve(parts: &[&str]) -> io::Result<String>`: `path.resolve(...parts)`.
- `fn relative_in(cwd: &str, from: &str, to: &str) -> String`: `path.relative(from, to)` in the folder `cwd`.
- `fn relative(from: &str, to: &str) -> io::Result<String>`: `path.relative(from, to)`.
- `fn cwd() -> io::Result<String>`: `process.cwd()`.

### `js (errors)`

`Error.message` of the system, as Node writes it.

- `fn error_code(error: &io::Error) -> Option<&'static str>`: `error.code` of Node, such as `ENOENT`; None when the error is none of the system.
- `fn system_error(error: &io::Error, syscall: &str, paths: &[&str]) -> String`: `error.message` of a failed call of `fs`.

### `Env`

`process.env`, with the one thing that the JavaScript keeps in it under a symbol: the state folder of a run.

- `struct Env`: An environment: the variables, a map to every reader, and the state folder that a run is given in place of its own.
- `fn Env::new() -> Self`: The value with nothing set, or made from what is given.
- `fn Env::from_process() -> Self`: The environment of this process.
- `fn Env::with_state_folder(&self, folder: &str) -> Self`: A copy for a run with a state folder of its own (`ksproxy doctor` opens its targets in a temporary one).
- `fn Env::state_folder(&self) -> Option<&str>`: The state folder of this run, when it has one of its own.

### `paths`

src/paths.js: the folders of ksproxy, the files in them, and the client programs.

- `const PROJECT_KEY: &str`: The variable that names the project of a command.
- `const PROJECT_RULE: &str`: The message for a project name that breaks the rule.
- `const PROJECT_DEFAULT: &str`: The name that means the default inventory wherever --project is taken: it is never the name of a project.
- `const REVIEW_SOCKET_NAME: &str`: The file of the review socket.
- `const CALL_SOCKET_NAME: &str`: The file of the call socket.
- `const CONTROL_SOCKET_NAME: &str`: The private socket of the owner's own commands to the running `ksproxy start`; the agent's side never uses it.
- `const ASK_SOCKET_NAME: &str`: The private socket of the ssh password helper to the running `ksproxy start`.
- `const PLATFORM: &str`: `process.platform` of the machine this runs on.
- `fn is_case_insensitive(platform: &str) -> bool`: Whether file names of the platform differ only by case.
- `const DATA_VOLUME: &str`: The folder under which macOS has the files of the disk a second time.
- `const MAC_STARTS: [&str; 3]`: macOS takes each of these from the start of a path before it looks.
- `fn drop_data_volume(p: &str, platform: &str) -> String`: On macOS the same file can be named with or without the leading /System/Volumes/Data.
- `fn home_dir() -> Result<String, String>`: `os.homedir()`.
- `fn expand_home(p: &str) -> Result<String, String>`: A leading `~` or `~/` as the home folder.
- `fn config_dir(env: &Env) -> Result<String, String>`: The folder of the inventory.
- `fn is_project_name(name: &str) -> bool`: The rule of a project name: /^[a-z0-9][a-z0-9_-]{0,23}$/.
- `fn project_of(env: &Env) -> Result<Option<&str>, String>`: The project of a command, or None.
- `fn with_project(env: &Env, name: Option<&str>) -> Env`: A copy of `env` for one project, or for none: an inherited value is removed first, so only the flag chooses.
- `fn projects_dir(env: &Env) -> Result<String, String>`: The folder of the inventories of the projects.
- `fn inventory_path(env: &Env) -> Result<String, String>`: The inventory of this project, or the default one.
- `fn root_state_dir(env: &Env) -> Result<String, String>`: The state folder of every project and of the default session; the guards use it, never `state_dir`.
- `fn listen_dir(env: &Env) -> Result<String, String>`: The folder of the network listener and of its token: one for every project.
- `fn vault_dir(env: &Env) -> Result<String, String>`: The folder of the encrypted store: one for every project.
- `fn state_dir(env: &Env) -> Result<String, String>`: Where this session keeps its files.
- `fn init_command(env: &Env) -> Result<String, String>`: `ksproxy init`, for this project.
- `fn start_command(env: &Env) -> Result<String, String>`: `ksproxy start`, for this project.
- `fn check_command(env: &Env) -> Result<String, String>`: `ksproxy check`, for this project.
- `fn session_dir(env: &Env) -> Result<String, String>`: The folder of the running session.
- `fn log_dir(env: &Env) -> Result<String, String>`: The folder of the logs.
- `fn audit_log_path(env: &Env) -> Result<String, String>`: The audit log.
- `fn socket_dir(env: &Env) -> Result<String, String>`: The folder of the sockets.
- `fn socket_path(kind: &str, name: &str, env: &Env) -> Result<String, String>`: The socket `<kind>-<name>`, or why its path is too long.
- `fn review_socket_path(env: &Env) -> Result<String, String>`: The socket of the reviewer.
- `fn call_socket_path(env: &Env) -> Result<String, String>`: The socket of the brokered calls.
- `fn control_socket_path(env: &Env) -> Result<String, String>`: The socket of the owner commands.
- `fn ask_socket_path(env: &Env) -> Result<String, String>`: The socket of the password helper.
- `fn ssh_bin(env: &Env) -> String`: `KSPROXY_SSH` or `ssh`.
- `fn kubectl_bin(env: &Env) -> String`: `KSPROXY_KUBECTL` or `kubectl`.
- `fn mongosh_bin(env: &Env) -> String`: `KSPROXY_MONGOSH` or `mongosh`.
- `fn psql_bin(env: &Env) -> String`: `KSPROXY_PSQL` or `psql`.
- `fn mysql_bin(env: &Env, client: &str) -> String`: `client` is the target's "client": mysql or mariadb.
- `fn sqlite3_bin(env: &Env) -> String`: The sqlite3 of this machine; a file on a server is read by the sqlite3 of that server.
- `fn security_bin(env: &Env) -> String`: `KSPROXY_SECURITY` or `security` (macOS).
- `fn secret_tool_bin(env: &Env) -> String`: `KSPROXY_SECRET_TOOL` or `secret-tool` (Linux).
- `fn ensure_dir(dir: &str) -> Result<(), String>`: Makes the folder and the ones above it, and gives it mode 0700.
- `fn random_hex(bytes: usize) -> io::Result<String>`: `bytes` random bytes of the system as hex, for the name of a file; not for a key or a token.
- `fn write_file_atomic(file: &str, text: &[u8], keep: impl FnOnce() -> bool) -> Result<bool, String>`: Writes through a temporary file and a rename, mode 0600, so that a reader sees the old text or the new one.

### `text`

src/text.js: short forms of text and sizes, and text that is safe on a terminal.

- `fn clip(text: &str, max: usize) -> String`: The text, or its first `max - 1` UTF-16 units and `…` when it is longer than `max`.
- `fn size_text(bytes: u64) -> String`: A number of bytes in a short form: 900 B, 1.5 KiB, 9.4 MiB.
- `fn sanitize_for_terminal(text: &str) -> String`: The text with each character that could change what a terminal shows written as `\uXXXX`.

### `shared`

src/kinds/shared.js: what several kinds use.

- `const REVIEWED: &str`: The line of AGENT.md for a target with a reviewer.
- `const MAX_JSON_DEPTH: usize`: The most levels of objects and arrays that a call's arguments or a request body may hold, the object itself counted as the first level.
- `fn too_deep(value: &Value, limit: usize) -> bool`: Whether a value holds more than `limit` levels of objects and arrays, found without recursion.
- `fn json_forms(values: &[&str]) -> Vec<String>`: Each value as JSON writes it inside a string, where that is not one of the values as it is.
- `fn json_body_forms(values: &[&str]) -> Vec<String>`: `json_forms` for the body of a service whose JSON writer is not known: as `JSON.stringify` writes it, that with `\/` for a slash, and that with `<`, `>` and `&` written as Go and Rails write them.
- `fn echo_forms(value: &str) -> Vec<String>`: The forms of a secret value that a server may print, where they differ from the value, each of 8 characters or more: the token alone of `Token abc`, the value without the spaces and line ends at its ends, the `id:key` of an Elasticsearch API key and its key, and each of these and the value percent-encoded and as form text.

### `refs`

The small functions of src/credentials.js about references, which several parts use.

- `fn secret_name_of(reference: &str) -> Option<&str>`: The variable that a reference or a variable's name stands for, or None for a source that has none.
- `fn is_plain_user(reference: &str) -> bool`: Whether a reference stands for a plain user name of credentials, which is no secret.
- `fn shown_ref(key: &str, reference: &str) -> String`: What a text calls the value of the key of credentials that stands in a field: the name of an old field as it is, else the key with the source, never a path or the line of bash.
- `fn is_secret_ref(value: &Value) -> bool`: Whether the field kubeconfig, identityFile or clientConfig of a validated entry holds the reference of a source, not a path: a path there is always absolute, and no reference starts with "/".
- `struct NotSet`: What the text of a missing secret or variable names.
- `fn not_set_name(message: &str) -> Option<NotSet>`: Whether a line of start or doctor ends with the text of a missing secret or variable, after the key of credentials that named it; a text of another program that only ends alike is not one.

### `checks`

src/checks.js and the small checks of the same kind that several parts share (plans: rust, section 3).

- `struct InventoryError`: An error of the inventory, with its whole text.
- `type Checked<T> = Result<T, InventoryError>`: What a check gives.
- `const SSH_CONNECTION_KEYS: [&str; 6]`: The fields of the connection to a server: an ssh target has them, and so has a new server of a port forward.
- `const KUBE_CONNECTION_KEYS: [&str; 3]`: The fields of the connection to a cluster, the same way.
- `const CLUSTER_HOST: &str`: The host of the route through a cluster: no ssh host has a ":", so none is ever taken for one.
- `const LOADER_PREFIXES: [&str; 2]`: The starts of the variables that a program's loader reads.
- `const DEFAULT_OUTPUT_KIB: u64`: The output limit of a target, in KiB per stream: the default, and the most `maxOutputKiB` may set.
- `const MAX_OUTPUT_KIB: u64`: The most `maxOutputKiB` may set.
- `const END_PART_KIB: u64`: The end of a stream that a cut answer also shows when the whole stream was read, in KiB.
- `fn is_host(value: &str) -> bool`: A host.
- `fn is_target_name(value: &str) -> bool`: The name of a target.
- `fn is_session_variable(name: &str) -> bool`: Whether the name is one that the session needs.
- `fn is_secret_name(value: &str) -> bool`: Whether value has the form of the name of a variable that holds a secret.
- `fn check_secret_variable(value: &Value, at: &str, holds: &str) -> Checked<String>`: `holds` says what the variable holds, for the message: "the secret" where the JavaScript gives none.
- `fn check_keys(object: &Object, allowed: &[&str], place: &str) -> Checked<()>`: Refuses a key that is not in the list.
- `fn port_used(place: &str, port: u16) -> InventoryError`: The error of a port that two entries name.
- `fn check_port(value: &Value, place: &str, seen: &mut BTreeSet<u16>) -> Checked<u16>`: A port from 1024 to 65535 that no other entry names; it is added to `seen`.
- `fn check_host(value: &Value, place: &str) -> Checked<String>`: A host name, never one that starts with "-".
- `fn absolute_path(value: &Value, place: &str) -> Checked<String>`: A path that is absolute, with a leading `~/` expanded.
- `fn check_file_roots(value: Option<&Value>, place: &str) -> Checked<Option<Vec<String>>>`: The optional `fileRoots` of a target; None is a field that is left out.
- `fn check_identity_file(value: Option<&Value>, place: &str) -> Checked<Option<String>>`: The optional private key of an ssh connection that start opens.
- `fn check_integer(value: Option<&Value>, fallback: Value, min: i64, max: i64, place: &str) -> Checked<Value>`: The field, or `fallback` when it is left out.
- `fn output_kib(target: &Value) -> u64`: The output limit of a target in KiB per stream: its `maxOutputKiB` when that is an integer in range.
- `fn check_password_env(value: Option<&Value>, at: &str, options: &[String]) -> Checked<Option<String>>`: The field `passwordEnv`: the name of the variable that holds the password of an ssh login.
- `fn check_kubeconfig_path(value: Option<&Value>, place: &str) -> Checked<String>`: The kubeconfig of an entry, expanded.
- `fn check_program(value: &Value, place: &str) -> Checked<String>`: The program of a command or MCP target: a plain name, or an absolute path, written or after `~/`.
- `fn check_to(to: &Value, jumped: bool) -> Result<(), String>`: The address of a service behind ssh: host:port, or `[v6]:port` without jumps.
- `fn known_hosts_files(options: &Value) -> Vec<String>`: The known hosts files that `UserKnownHostsFile` of the options names, so that no local target may change them.
- `const MAX_SSH_OPTIONS: usize`: The most ssh settings that `options` may hold.
- `fn check_allow(entry: &Object, place: &str, any: bool, program: bool) -> Checked<Allow>`: The field `allow`: no rules when it is left out.
- `fn check_block(entry: &Object, place: &str) -> Checked<Vec<String>>`: The field `block`: no rules when it is left out.
- `fn check_common(kind: &str, entry: &Value, index: usize, seen: &mut BTreeMap<String, String>) -> Checked<String>`: The name and description of an entry of a kind; gives the place that messages name it by.
- `fn check_review(entry: &Object, place: &str, reviewers: &Object, allow: &Allow, programs: bool) -> Checked<Object>`: The field `review`: an object with `review` when the entry has one, else an empty one.
- `fn check_ssh_options(value: Option<&Value>, place: &str) -> Checked<Vec<String>>`: The optional ssh settings of a connection that start opens, each "Key=Value": none when they are left out.
- `fn ssh_connection(entry: &Object, place: &str) -> Checked<Object>`: The connection to a server, the fields of `SSH_CONNECTION_KEYS`.
- `fn check_tunnel(value: &Value, place: &str) -> Checked<Object>`: The route of a service target, the field `tunnel`.
- `fn kube_connection(entry: &Object, place: &str, seen: &mut BTreeSet<u16>) -> Checked<Object>`: The connection to a cluster, the fields of `KUBE_CONNECTION_KEYS`.
- `fn name_looks_secret(name: &str) -> bool`: Whether a name (of a header, a variable or a query) says that its value is a secret.
- `fn secret_like(name: &str, value: &str) -> Option<&'static str>`: "value" when the value is a secret by its form, "name" when the name says so, "maybe" when the value is long and random, else None.
- `fn is_strong_secret(name: &str, value: &str) -> bool`: Whether a field surely holds a secret; a field that takes plain values refuses these.
- `fn is_target_name(value: &str) -> bool`: The name of a target (`NAME_RE`): `^[a-z0-9][a-z0-9-]{0,30}$`. That of a project is `paths::is_project_name`.
- `fn target_warnings(own: Option<Vec<String>>, target: &Object) -> Vec<String>`: Every warning of start and check for a target: those of its kind, or of its allow rules.
- `const MAX_HEADERS: [(&str, usize); 2]`: The most entries of `headers` and of `secretHeaders`.
- `fn header_group(name: &str) -> Option<&'static str>`: The group of a header name that ksproxy sets itself or that changes what a server does with a request.
- `fn header_name_refusal(name: &str, mcp: bool, plain: bool) -> Option<&'static str>`: Why a header name may not be given, or None.
- `fn header_place(field: &str, name: &str, n: usize) -> String`: The place of the header number `n` in a message.
- `fn check_header_fields(entry: &Object, place: &str, mcp: bool) -> Checked<Object>`: The header fields of an entry, checked: an object with those that the entry has.

### `json_place`

src/json-place.js: where a text stops being valid JSON, and where a key stands twice.

- `struct Place`: A place in a text, both counted from 1.
- `struct Repeated`: The second place of a key that stands twice; `parent` is None for the outermost object.
- `fn json_error_place(text: &str) -> Option<Place>`: The place where the text stops being valid JSON, or None.
- `fn repeated_key(text: &str, inside: &[&str]) -> Option<Repeated>`: The first key of a valid JSON document that stands a second time in one object: the outermost one, or the one directly under each of its keys that `inside` names.

### `rules_id`

src/rules-id.js: the version id of the rules of a target, and the place of the rule that decided a call, as the log keeps them.

- `const ID_LENGTH: usize`: The length of a version id: the first hex characters of the sha256.
- `const REVIEW_AT: &str`: ruleAt of a call that a reviewer approved.
- `fn is_rules_id(text: &str) -> bool`: Whether a text is a version id.
- `fn canonical_json(value: &Value) -> String`: A value as JSON with the keys of every object sorted, whatever their order in the file, and nothing cut.
- `fn block_list(block: &Value) -> Value`: The block list as it is hashed: a list, empty when the target has none.
- `fn rule_at_of(decision: &Value, allow: &Value) -> Option<String>`: The rule that decided a call, from the decision of its kind, or None when the decision says nothing that fits.
- `fn rule_at_place(rule_at: &str) -> Option<(&'static str, u32)>`: The list ("allow" or "block") and the index that a ruleAt names, or None for a form with no index.

### `server_change`

src/server-change.js: the server of a target whose connection comes from a string (uriEnv), kept only in memory, and the line of a reconnect that uses another server.

- `fn server_address_of(kind: &str, uri_env: Option<&str>, address: impl FnOnce() -> Option<String>) -> Option<String>`: What start keeps for a target with `uriEnv` of such a kind: the address that `address` gives ("host:port" or "[v6]:port"), its host in one spelling; None else, and `address` is then not called.
- `fn server_moved(uri_env: &str, before: Option<&str>, now: Option<&str>) -> Option<String>`: The text of the line when `before` and `now` are two known servers that differ.

### `opening_line`

src/opening-line.js: the OPENING line of one target on the screen of `ksproxy start`.

- `const OPENING_MS: u64`: How long the open of a target may take before its line is shown.
- `trait Exclusive: Send + Sync`: The terminal, as far as the line needs it (`terminal.exclusive`).
- `struct Free`: A terminal that never has a question open.
- `struct Notice`: The notice of one open.
- `fn Notice::new(show: Box<dyn Fn() + Send + Sync>, ms: u64, exclusive: Arc<dyn Exclusive>, stop: watch::Receiver<bool>) -> Self`: The value with nothing set, or made from what is given.
- `fn Notice::none() -> Self`: The notice for a caller that shows none.
- `async fn Notice::now(&self)`: Shows the line at once, after a question that is open.
- `fn Notice::start(&self)`: Starts the timer of `ms`.
- `fn Notice::end(&self)`: From now on nothing is shown.
- `struct Opening`: What `start` gives to show the line.
- `fn notice_of(kind: &str, name: &str, description: &Value, opening: Option<&Opening>, stop: watch::Receiver<bool>) -> Notice`: The notice of the open of one target, or of one port of the owner; none when the caller shows none.

### `self_part`

src/self.js and the variable of src/entry.js: ksproxy starts itself as a part of itself (the ssh password helper, the page of `ksproxy start --view`), and `KSPROXY_PART` names that part.

- `const PART_VARIABLE: &str`: The variable that names the part of ksproxy that a process is.
- `enum Part`: A part that a process of ksproxy can be in place of the command line.
- `fn Part::value(self) -> &'static str`: The value of the variable.
- `fn take_part(env: &mut Env) -> Option<Part>`: The part that this process is, taken out of `env` so that no process started from it gets the variable.

### `session`

src/session.js: the session of a running ksproxy, and what tells whether a process is still the one it was.

- `const SESSION_FILE: &str`: The file of the session.
- `fn write_session(dir: &str, session: &Value) -> Result<(), String>`: Writes the session file, mode 0600.
- `fn read_session(dir: &str) -> Option<Value>`: The session of the file, or None when there is none that can be read.
- `fn ps_env(env: &Env) -> Env`: The environment of a `ps`.
- `fn parse_lstart(text: &str) -> Option<i64>`: The `lstart` of a `ps` run with `ps_env`, in milliseconds since 1970.
- `fn process_start_time(pid: i32) -> Option<i64>`: The start time of a process in milliseconds, or None when it cannot be found.
- `fn command_line(pid: i32) -> Option<String>`: The command line of a process as `ps` shows it, whole and trimmed.
- `fn holds_socket(command: Option<&str>, socket: &str) -> bool`: Whether a command line holds the socket path whole: after the start of the line, white space or "=", and before the end of the line or white space.
- `fn is_proxy_command(command: &str, program: Option<&str>) -> bool`: Whether a command line is the proxy a record names: it holds " proxy ", or it is only the recorded program name.
- `fn born_of_stat(stat: &[u8]) -> Option<String>`: The fork time of a process in ticks since the boot (field 22 of /proc/PID/stat), from the text of that file.
- `fn born_of(pid: i32) -> Option<String>`: `born_of_stat` of the process; None on other systems than Linux and when it cannot be read.
- `fn machine_mark() -> String`: Where the pid of a process means something: on Linux the id of this boot and the pid namespace; the platform when either cannot be read, and on other systems.
- `fn signal(pid: i32, signal: i32) -> io::Result<()>`: `process.kill(pid, signal)` for one process; the number 0 only asks.
- `fn signal_group(leader: i32, signal: i32) -> io::Result<()>`: The signal to every process of the group that `leader` leads.
- `fn pid_gone(pid: i32) -> bool`: Whether the process is gone: signal 0 fails with ESRCH.
- `fn pid_of(value: &Value) -> Option<i32>`: The pid of a value of a record: a positive whole number.
- `fn pid_alive(pid: i32) -> bool`: Whether a process has this pid, also one of another user.
- `fn is_live(session: &Value) -> bool`: Whether the process of a session or record runs: its `pid`, and when it has `processStartedAt`, that start time.
- `fn live_session(dir: &str, live: impl Fn(&Value) -> bool) -> Option<Value>`: The session of the folder when `live` says it runs.
- `fn clear_session(dir: &str) -> io::Result<()>`: Removes the session file.

### `started`

src/started.js: the programs that this ksproxy started, so that none stays when it ends.

- `struct Program<'a>`: What `noted` keeps of a program.
- `struct List`: The list of one process.
- `fn List::open(env: &Env, pid: i32) -> Result<List, String>`: The list of the process `pid`, in the root state folder of `env`.
- `fn List::noted(&self, pid: i32, program: &Program) -> u64`: Notes that the program `pid` was started.
- `fn List::forget(&self, id: u64)`: The program is gone.
- `fn List::end(&self)`: SIGKILL to each program that is still in the list.
- `fn open_list(env: &Env) -> Result<Guard, String>`: Opens the list of this process.
- `struct Guard`: Ends what is listed when it is dropped.
- `fn exit(code: i32) -> !`: `process.exit`: ends the listed programs first.
- `struct Noted`: A program in the list of this process.
- `fn Noted::forget(self)`: The program is gone.
- `fn noted(pid: Option<u32>, program: &Program) -> Noted`: Notes a program in the list of this process.
- `struct Starting`: The right to start one program: taken before the spawn and given to the list with it, so that no program is started that `end_listed` would not see.
- `fn starting() -> Option<Starting>`: None once ksproxy is ending: then nothing is started.
- `fn Starting::noted(self, pid: Option<u32>, program: &Program) -> Noted`: Notes the program that was just spawned, and lets others start.
- `fn spawn_alone<T>(spawn: impl FnOnce() -> T) -> T`: Starts one program while no other one is being started. Every spawn goes through it, under `starting()` or not: a child holds the pipes of its neighbours until it runs its own file. A child that hangs before that (a program or folder on a dead network share) holds up every other start and `port_is_held`, and no time limit runs until its own spawn has returned.
- `fn port_is_held(port: u16) -> bool`: Whether a bind of 127.0.0.1 at the port fails because something holds it. It makes no connection. The calling thread must hold no `Starting`: it would wait for itself.
- `fn end_listed()`: Ends what is in the list of this process, closes the list and takes back the raw mode of the terminal.
- `struct RawMode`: The terminal in raw mode, as `setRawMode(true)` of Node sets it.
- `fn RawMode::enter(fd: RawFd) -> io::Result<RawMode>`: Sets raw mode; the guard takes it back.
- `struct Claim`: Held by a part while it listens for the stop signals itself, so that the list leaves them to it.
- `fn Claim::new() -> Claim`: Claims the stop signals while the guard lives.
- `async fn end_leftovers(env: &Env, pid: i32, grace: Option<Duration>) -> Vec<String>`: Ends what each ksproxy that is gone left, of every project, and gives the lines to show.

### `exec`

src/exec.js: run a program with a time limit and an output limit.

- `fn command(program: &str, env: &Env) -> Command`: The command of a program with this environment and no other variable.
- `fn run_sync(program: &str, args: &[&str], env: &Env, timeout: Duration) -> Option<(Option<i32>, Vec<u8>)>`: Blocks its thread, up to the time limit: async code calls it in `spawn_blocking`.
- `fn programs_below(roots: &[(i32, f64)], ps: &str) -> Option<Vec<(i32, f64)>>`: Runs `ps` and blocks: async code calls it in `spawn_blocking`.
- `fn signal_each(pids: &[i32], signal: i32)`: Sends the signal to each pid; one that ended is passed over.
- `fn end_programs(roots: Vec<(i32, f64)>) -> Vec<(i32, f64)>`: Runs `ps` and blocks: async code calls it in `spawn_blocking`.
- `struct Options<'a>`: What `run` runs a program with.
- `fn Options::new(env: &'a Env) -> Self`: The defaults of `run`.
- `struct Ran`: What a run gave.
- `async fn run(file: &str, args: &[&str], options: Options<'_>) -> Ran`: Runs a program.
- `fn minimal_env(env: &Env, extra: &Env, own: bool) -> Env`: PATH, HOME, LANG, LC_ALL and TMPDIR of `env`, with `own` its KSPROXY_ variables too, and `extra` over both.

### `login_texts`

src/kinds/ssh/login-texts.js and the texts of src/kinds/ssh/password-login.js: how an ssh login with a saved password ends.

- `const NOT_ANSWERED: &str`: How a login ends: the question was not answered.
- `const CANNOT_SHOW: &str`: How a login ends: a question that cannot be shown.
- `const HELPER_NO_ANSWER: &str`: How a login ends: the helper gave no answer.
- `const NO_TERMINAL: &str`: How a login ends: a question and no terminal.
- `const RECONNECT_CANNOT: &str`: How a login ends: a question at a reconnect.
- `fn refused_text(name: &str) -> String`: The text for what was refused.
- `fn after_it_got_text(code: Option<i32>, name: &str) -> String`: For openMaster: ssh failed after this login gave it the value.
- `fn end_text(error: Option<&str>, given: bool, name: &str, code: Option<i32>) -> String`: The text of a login whose ssh exited with `code`: the login's own error first, then the value it gave, then the code.
- `fn way_out_of(reference: &str, from: &str) -> String`: The line that tells how to replace a secret that a server refused, by where its value came from: "file", "bash", "env", "command", or else the store.
- `fn refused_by_server(error: &str, name: &str) -> bool`: Whether the error of a failed login is one of the two that say the server may have refused the value it got.
- `fn key_alone_text(error: &str, missing: &str) -> String`: The error of an open that tried the key alone, as the value was not found.
- `fn not_needed(name: &str) -> String`: The text of a login that got its value and never needed it.

### `mcp_names`

What the agent side reads of the mcp kind (src/kinds/mcp/export.js, index.js, login.js), so that it needs no other part.

- `const MAX_NAME: usize`: The most characters of the name of a tool that the agent gets.
- `const SESSION_BUDGET: usize`: The most bytes of the tools of a session.
- `const TOOLS_FILE: &str`: The file of the session that holds them.
- `const TOKEN_REFUSED: &str`: The reason of a refused token.
- `const LOGIN_ENDED: &str`: The reason of an ended browser login.
- `const REFUSED_REASONS: [&str; 2]`: The closed list of the reasons of a target whose credential the server refused after the open.
- `fn refused_text(target: &str) -> String`: The one text the agent gets for a refused target.
- `fn describe_rule(rule: &Value) -> String`: `describeRule` of src/kinds/mcp/rules.js: a rule as one line, the tool and then its named arguments as compact JSON.

### `store_file`

`readFileOfStore` of src/vault.js: how ksproxy reads a file of the secret store, which other parts read too.

- `const MAX_STORE_FILE_BYTES: usize`: The most bytes of a file of the store.
- `const UNREADABLE: &str`: The texts of the `VaultError` of a file that cannot be used.
- `const NOT_REGULAR: &str`: The store file is no regular file.
- `const TOO_LARGE: &str`: The store file is over the limit.
- `fn read_file_of_store(file: &str) -> Result<Option<Vec<u8>>, &'static str>`: The bytes of a file of the store, or None when it is not there.

### `answers`

Checks a port against the recorded answers of the Node version: rust/answers/README.md says what a line holds.

- `struct Thrown`: What a port gives where the JavaScript throws.
- `fn Thrown::with_short(message: impl Into<String>, short: impl Into<String>) -> Self`: An error with its short text.
- `fn check(module: &str, function: &str, port: impl FnMut(&mut [Value]) -> Result<Value, Thrown>) -> usize`: Checks every recorded call of `function` in src/<module>.js: the same value or error, and the same change of the arguments.
- `fn check_marked(module: &str, function: &str, port: impl FnMut(&mut [Value], bool) -> Result<Value, Thrown>) -> usize`: As `check`, for a function with `marked` lines: the port gets true for a call that was made while the rule tester marks, and then gives the `trace` too.
- `fn check_in(dir: &Path, module: &str, function: &str, mut port: impl FnMut(&mut [Value], bool) -> Result<Value, Thrown>) -> usize`: `check_marked` with the answer files of another folder.
- `fn undefined() -> Value`: `undefined`, as the answer files write it.
- `fn is_undefined(value: &Value) -> bool`: Whether a recorded value is `undefined`.
- `fn number(number: f64) -> Value`: A number as the answer files write it.
- `fn bytes(value: &Value) -> Option<Vec<u8>>`: The bytes of a recorded Buffer.
- `fn from_bytes(bytes: &[u8]) -> Value`: A Buffer as the answer files write it.
- `fn items<'a>(value: &'a Value, kind: &str) -> Option<&'a Vec<Value>>`: The items of a recorded Set, or the pairs of a recorded Map.
- `fn collection(kind: &str, items: Vec<Value>) -> Value`: A Set (`"set"`) or a Map (`"map"`, items are pairs) as the answer files write it.
- `fn in_node_words(value: Value) -> Value`: An answer of the port in the words of Node, where they differ only by the time that a match may take.

### `jumps`

`parseJump` of src/kinds/ssh/master.js, with what it needs: the checks of the inventory and the `ssh` part read a jump the same way.

- `const MAX_JUMPS: usize`: The most jumps of a connection.
- `const JUMP_SETTINGS: [&str; 20]`: The settings that `-o` of a jump may give.
- `fn option_settings() -> impl Iterator<Item = &'static str>`: The keys that `options` of a connection may hold: the settings of a jump but IdentityFile (it has its own field), and WarnWeakCrypto, a setting for the ssh of this machine.
- `fn zsh_equals_word(word: &str) -> bool`: A word that zsh may rewrite with a non-default setting: a leading "=", "==" or ":=".
- `fn hop_starts_with_dash(value: &str) -> bool`: Whether a ProxyJump or -J value starts the login or the host of a later hop with "-", which ssh would read as an option.
- `struct Jump`: One jump: its options (flags and values, in order) and its server.
- `fn parse_jump(words: &[String]) -> Result<Jump, String>`: Checks the words of one jump.

### `allowlist`

src/allowlist.js: the rules that allow a call.

- `enum Allow`: The allow list of a target: everything, or the calls that a rule matches.
- `fn Allow::read(value: &Value) -> Result<Allow, String>`: The list of a target as JSON holds it.
- `struct Refused`: A refused call.
- `enum Decision`: The answer to a call, with a trace when it was made while marking is on (`marked`).
- `fn Decision::is_allowed(&self) -> bool`: Whether the decision allows the call.
- `fn Decision::trace(&self) -> Option<&Trace>`: The trace, while the rule tester marks.
- `fn Decision::to_json(&self) -> Value`: The form of the JavaScript, with its keys in the same order.
- `struct RuleDetail`: The arguments that the stars and the `...` of a rule matched, or that a regex rule matched.
- `fn match_rule_detail(args: &[String], rule: &str) -> Option<RuleDetail>`: None when the rule does not match the arguments.
- `fn match_rule(args: &[String], rule: &str) -> bool`: Whether the words match the rule.
- `fn count_rules(rules: Option<usize>) -> String`: The count of rules for the UP line of a target, None for "any".
- `fn describe_allow(allow: &Allow) -> String`: The rules as the agent notes show them.
- `fn decide(args: &[String], allow: &Allow) -> Decision`: The decision of the first rule that matches.
- `fn decide_with(args: &[String], allow: &Allow, matches: impl Fn(&[String], &str) -> bool) -> Decision`: `decide` for a kind whose words need a matching of their own.
- `fn decide_named(args: &[String], allow: &Allow, check: impl Fn(&[String], &[bool], Option<&str>) -> Option<Refusal>) -> Decision`: `decide_named_with` with the naming of this module, which most kinds use.
- `fn decide_named_with(args: &[String], allow: &Allow, check: impl Fn(&[String], &[bool], Option<&str>) -> Option<Refusal>, matches: impl Fn(&[String], &str, usize) -> Option<Vec<bool>>) -> Decision`: `decide` for a kind whose built-in checks know which arguments a rule names.
- `struct AllowError`: A refusal of a reader.
- `fn AllowError::new(message: impl Into<String>, short: impl Into<String>) -> AllowError`: An error with its message and short text.
- `fn AllowError::at(self, at: usize) -> AllowError`: The same error with the place of the refused character.
- `struct Refusal`: A refusal of a check.
- `fn Refusal::new(reason: impl Into<String>, short: impl Into<String>) -> Refusal`: A refusal of a check, with its reason and short text.
- `fn Refusal::needs(self, needs: impl Into<String>) -> Refusal`: The same refusal with what it needs.
- `fn rule_tokens(rule: &str) -> Vec<String>`: The words of a rule, split at white space.
- `fn is_regex_rule(rule: &str) -> bool`: Whether the rule is a `regex(...)` rule.
- `fn regex_source(rule: &str) -> &str`: The pattern of a regex rule.
- `fn validate_rule(rule: &str) -> Result<(), String>`: Whether the text can be a rule, else why not.
- `struct WordMatch`: What a word rule matched: the arguments of its stars and of its `...`, and the indexes of the arguments that a literal word, or `\*`, matched.
- `fn match_words(args: &[String], tokens: &[String]) -> Option<WordMatch>`: A word rule already split into its words, for a kind that splits its rules its own way (SQL).
- `fn rule_sample(rule: &str, sample: &str) -> Option<Vec<String>>`: A word rule as the simplest command it allows: literals as written, `\*` as `*`, each `*` as `sample`, `...` left out.
- `fn is_safe_token(word: &str) -> bool`: Whether the word is not empty and holds plain characters only.
- `fn not_text() -> AllowError`: The refusal of a command that is no text.
- `fn tokenize_ssh_command(command: &str) -> Result<Vec<String>, AllowError>`: The words of a command that holds plain words only and does not start with `-`.
- `fn split_command(command: &str) -> Result<Vec<String>, AllowError>`: The words of a command as `tokenize_ssh_command` cuts them, with a control character refused anywhere, and without its checks of plain words.
- `fn plain_words_refusal(words: &[String], named: &[bool]) -> Option<Refusal>`: The checks of `tokenize_ssh_command` after the split, in its order, for the words that are not named: each word made only of plain characters, then a first word that does not start with `-`.
- `fn check_raw_ssh_command(command: &str) -> Result<(), AllowError>`: Checks a command that goes to a shell as it is: not too long, not empty, no control character, no `-` at its start.
- `enum Mark`: A place that a decision stands on, in UTF-16 units.
- `struct Trace`: What decided.
- `fn Trace::new(by: &'static str, at: Option<usize>, marks: Vec<Mark>) -> Trace`: A trace of a decision.
- `fn Trace::to_json(&self) -> Value`: The form of the JavaScript, for the page and the recorded answers.
- `fn Mark::to_json(&self) -> Value`: The mark as the JavaScript writes it.
- `fn marked<T>(work: impl FnOnce() -> T) -> T`: Runs work, which decides, with marking on: each decision made in it gets a trace.
- `fn trace_when_marking(make: impl FnOnce() -> Trace) -> Option<Trace>`: The trace that `make` gives, while marking is on.
- `fn with_at(refusal: Refusal, at: Vec<usize>, character: Option<usize>) -> Refusal`: A refusal of a check with the indexes of the words it refuses, and the place of the refused character in the first of them, while marking is on; else the refusal itself.
- `fn reader_trace(error: &AllowError) -> Trace`: The trace of a refusal of a reader: the place of the character it refuses, when the error has one.
- `fn word_marks(words: &[String], named: &[bool], role: &'static str) -> Vec<Mark>`: The marks of the words of a rule that decided: a word that it names gets `role`, every other word `wild`.
- `fn refusal_trace(words: &[String], refusal: &Refusal, at: Option<usize>) -> Trace`: The trace of a refusal of a check on the words, made under the rule at index `at`.
- `fn match_named(args: &[String], rule: &str, way: usize) -> Option<Vector>`: None when the rule does not match the arguments, or has no such way of naming them; else for each argument whether way number `way` names it.
- `fn group_places(source: &str, text: &str) -> Option<Vec<Option<(usize, usize)>>>`: The places [start, end) of the groups of a match of the pattern, from start to end, on the text; None for a group that took no part.
- `fn written_in_pattern(word: &str, source: &str) -> bool`: Whether the pattern holds the word as a whole word, by its text alone: see `word_places`.
- `fn named_in_pattern(word: &str, source: &str) -> Option<bool>`: Whether the pattern has a place that spells the word standing alone, as the naming reads it, in one of its alternatives outside every group.
- `fn naming_readings() -> usize`: How many readings this thread has made: for the tests, which count them.
- `fn rule_warning(rule: &str) -> Option<&'static str>`: The warning of a regex rule that can be very slow.
- `fn allow_warnings(allow: &super::Allow) -> Vec<String>`: The warnings of start and check for the allow rules.
- `fn field_warnings(allow: &super::Allow, mut decide_sample: impl FnMut(&[String], &str, usize) -> Decision) -> Vec<String>`: The warnings of the word rules that a field of the target stops.
- `fn run_ways(source: &str, text: &str) -> f64`: An upper bound of the work of a backtracking run of the pattern on the text, from start to end, in ways: each way a read of the pattern and the text.
- `const LOOKAROUNDS: [&str; 4]`: What opens a look-around.

### `block`

src/block.js: the block list of a target.

- `fn read_block(value: Option<&Value>) -> Result<Vec<String>, String>`: The block list of a target as JSON holds it: none for a target without one.
- `fn block_refusal(args: &[String], block: &[String]) -> Option<Decision>`: `block_refusal_with` for most kinds, whose words a rule matches as they are.
- `fn block_refusal_with(args: &[String], block: &[String], matches: impl Fn(&[String], &str) -> bool, named: impl Fn(&[String], &str) -> Option<Vec<bool>>) -> Option<Decision>`: None, or the refusal of the first rule of the block list that matches `args`, the very words that the kind matches a regex rule on.
- `fn describe_block(block: &[String]) -> String`: The block rules, for the line of the agent notes.
- `fn rule_covers(block: &[String], allow: &[String]) -> bool`: Whether the word rule of the block tokens matches every command that the word rule of the allow tokens matches.
- `fn negative_look(rule: &str) -> bool`: Whether a rule is a regex rule that writes a negative look-around, `(?!` or `(?<!`, anywhere, also escaped.
- `fn block_warnings(allow: &Allow, block: &[String]) -> Vec<String>`: `block_warnings_with` for the kinds whose rules are split at white space.
- `fn block_warnings_with(allow: &Allow, block: &[String], tokens_of: impl Fn(&str) -> Option<Vec<String>>) -> Vec<String>`: The warnings of start and check: the slow block rules, then the allow rules that a block rule makes dead.

### `spans`

src/spans.js: the places in a call, as the log keeps it, that made its decision, in UTF-16 units of the logged text, for a highlight worked out when a line is shown.

- `const MAX_SPANS: usize`: The most spans of one decision.
- `const SPAN_ROLES: [&str; 5]`: The roles of a span.
- `struct WordPlace`: A word: where it starts in the logged text, its length, and how many of its units the logged text keeps as they are.
- `struct Places`: The logged text of a call with the places of its words.
- `fn command_places(command: &str) -> Places`: The words of a command of ssh, local and command: the runs of characters other than space and tab.
- `fn args_places(args: &[String]) -> Places`: The arguments of a kubernetes call: the first 50, each clipped, joined by single spaces; one after the 50th keeps nothing.
- `fn request_places(method: &str, path: &str, has_body: bool, text: &str) -> Places`: The words of an http request (the method, each segment of the path with its `/`, then `+body`) in `text`, the request as the log shows it: the method clipped to 20, the path as written clipped to 512, the query, then ` +body`.
- `fn statement_places(text: &str, words: &[(usize, usize)]) -> Places`: The words of a SQL statement, which the log keeps whole.
- `struct Span`: A place in the logged text to highlight; `group` is the number of the group for the role `group`.
- `fn Span::to_json(&self) -> Value`: The span as the JavaScript writes it.
- `fn spans_of(word_places: impl FnOnce() -> Option<Places>, trace: Option<&Trace>) -> Vec<Span>`: The spans of a call in its logged text, from the trace of its decision: each mark in the logged text, sorted, one span for marks of one role (not `group`) with only spaces and tabs between them, the same span once, at most MAX_SPANS.

### `block_words`

src/kinds/command/block-words.js: the warnings of a block rule that surely never matches a command of the command and kafka kinds.

- `fn rule_words(rule: &str) -> Vec<&str>`: The words of a word rule.
- `fn never_blocks_text(rule: &str) -> Option<String>`: The text of the warning for a block rule that surely never matches, whatever the kind, or None: a regex rule that writes what no command holds, or a word rule with a control character, since a command with one is refused before the block list.

### `time`

- `struct Broken`: The parts of a moment, the month from 1.
- `fn now_ms() -> i64`: Now, in milliseconds since 1970.
- `fn utc(ms: i64) -> Broken`: The moment in UTC.
- `fn local(ms: i64) -> Broken`: The moment in the time zone of this process (`TZ`).
- `fn iso_string(ms: i64) -> String`: `new Date(ms).toISOString()`.
- `fn date_ms(value: &serde_json::Value) -> Option<i64>`: `new Date(value).getTime()` for what a log holds: a number, a bool, null, or a text in the ISO 8601 form.
- `fn days_since_1970(year: i64, month: i64, day: i64) -> i64`: The days from 1 January 1970 to a day of the Gregorian calendar.

### `audit`

- `const MAX_LOG_BYTES: u64`: A log over this size is rotated.
- `const ROTATED_KEEP: usize`: How many rotated files are kept.
- `const DEFAULT_WIDTH: u64`: The width of a line when the one given is none.
- `const PORT_KIND: &str`: The kind column of the lines of a port of the owner, which is no kind.
- `const PORT_OPEN_EVENT: &str`: The entries of `ksproxy portforward`.
- `const PORT_CLOSE_EVENT: &str`: The entry of a closed port.
- `fn clip_entry(entry: &Object) -> Object`: The entry with its long texts cut to the limits of the log.
- `fn append_audit(file: &str, entry: &Object) -> Result<(), String>`: Writes one line of the log, mode 0600, with `ts` now when the entry has none.
- `fn rotated_logs(dir: &str) -> Vec<String>`: The rotated files of the folder, the newest first.
- `fn move_to_rotated(file: &str, dir: &str, when: i64) -> Result<String, String>`: Renames the file to a rotated name of the time `when` (milliseconds), with -2, -3 when the name is taken.
- `fn prune_rotated(dir: &str)`: Removes the rotated files but the newest five.
- `fn rotate_audit(file: &str, max_bytes: u64, now: i64, after_rename: impl FnOnce(&str)) -> Option<String>`: Rotates a log over `max_bytes` and prunes; the new path, or None when nothing was moved.
- `fn adopt_old_logs(session_dir: &str, file: &str)`: Moves the logs that an earlier version kept in the session folder to the log folder.
- `fn read_audit_entries(file: &str) -> Vec<(Object, String)>`: The entries of a log that are JSON objects, each with its line.
- `fn clock(ts: Option<&Value>) -> String`: HH:MM:SS of a `ts` in local time, or dashes.
- `fn format_duration(ms: &Value) -> String`: How long a call took, as a log line writes it; empty for what is no time.
- `struct StreamOptions`: How a log line is printed on a stream.
- `fn log_options_for(is_tty: bool, columns: Option<u64>, env: &Env) -> StreamOptions`: `columns`: of a terminal; None for a stream that is no terminal.
- `fn status_color(status: &str) -> Option<&'static str>`: The colour of a status word, or None.
- `type RuleText<'a> = dyn Fn(&str, &Value, &Value, &str) -> Option<String> + 'a`: The text of the rule `rule_at` of a target from the rules history, or None.
- `fn rule_shown(kinds: &Kinds, entry: &Object, rule_text: Option<&RuleText>) -> Option<String>`: The rule of a call as a reader shows it, or None.
- `fn http_status_of(entry: &Object) -> Option<u64>`: The status code of the web answer of a call entry, a whole number from 100 to 599.
- `fn up_text(entry: &Object) -> String`: The text of an UP entry that has its count: the description of the target and the count.
- `fn plain_ascii(text: &str) -> String`: The text with each space and each sign outside plain ASCII written as `\uXXXX`.
- `struct FieldOptions<'a>`: What `log_fields` is asked for.
- `struct Fields`: The cleaned text of every field of a log line.
- `fn Fields::to_object(&self) -> Object`: The fields as the JavaScript writes them.
- `fn log_fields(kinds: &Kinds, entry: &Object, options: FieldOptions) -> Option<Fields>`: The fields of the line of an entry, or None for an event that has no line.

## The engines

What the brokered kinds and `local` stand on. `http::tls::connect` fails every TLS connection until the package for TLS is there; nothing is sent in the clear for one.

### `command`

src/kinds/engines/command.js: runs one client program for a brokered kind: no shell, an empty private working folder, a small environment with the entries the kind gives, and a stop at the output limit.

- `const WORK_FOLDER: &str`
- `fn work_root(env: &Env) -> io::Result<String>`: The folder under the state folder that holds the working folder of each call: mode 0700, never a link or a file.
- `fn resolve_program(program: &str, env: &Env) -> Result<String, String>`: The program as it will run, with an absolute path (`resolveProgram` of src/kinds/command/index.js).
- `struct Client<'a>`: What a client program is run with.
- `struct Output`: What a call gave.
- `async fn run_client(client: Client<'_>) -> io::Result<Output>`: Runs the program.

### `connection_string`

src/kinds/engines/connection-string.js: reads the connection string of a database target: postgres, mysql and redis. It knows nothing of secrets, targets or inventory files; a kind gives the schemes it takes and the checks of its written fields. One function, `cut`, splits the raw text, and both `read_connection_string` and `hidden_parts` use it, so that the two never disagree on where the password is.  The texts. Every text here is meant to follow the name of the variable that held the string, directly: a sentence starts with a space and the text of a part's check with a colon. No text holds any part of the string: only fixed words, the allowed schemes, and option names from fixed lists.

- `struct Strings`: The schemes, the drivers that may follow a "+", and whether "jdbc:" may stand in front.
- `const POSTGRES_STRINGS: Strings`
- `const MYSQL_STRINGS: Strings`
- `const REDIS_STRINGS: Strings`
- `const MAX_STRING_BYTES: usize`: The longest string, in UTF-8 bytes.
- `const CANNOT_READ: &str`
- `const LATER_FORM: &str`
- `const SEVERAL_SERVERS: &str`
- `const NO_SERVER: &str`
- `const LOGIN_TWICE: &str`
- `const TLS_UNKNOWN: &str`
- `const NO_USER: &str`
- `const NO_PASSWORD: &str`
- `const NO_DATABASE: &str`
- `const USER_WITHOUT_PASSWORD: &str`
- `fn other_scheme(schemes: &[&str]) -> String`: The text for a string whose scheme is not one of `schemes`.
- `fn option_refused(name: &str) -> String`: The text for an option that would change the server, the login or the database; `name` is from the fixed list.
- `fn describe(name: &str, result: &str) -> String`: The whole text: the name of the variable, then a text of this file.
- `fn option_key(name: &str) -> String`: The name of an option, or its value, as names are compared: without case, "-" and "_".
- `fn later_form(text: &str) -> bool`: Whether the text holds a connection string in a form that is left for later: key=value (psql, .NET, Azure for redis), Go's tcp( or unix(, or JSON.
- `struct ConnectionOption`: One option of a read string
- `struct ConnectionString`: What a connection string holds.
- `type TextCheck<'a> = &'a dyn Fn(&str) -> Result<(), String>`: A check of one written field; its error is the text of that field without the value, such as "user: must be ...".
- `struct Checks<'a>`
- `fn read_connection_string(text: &str, strings: &Strings, check: &Checks<'_>) -> Result<ConnectionString, String>`: Reads a connection string.
- `fn is_tls_option(key: &str) -> bool`: Whether an option is a TLS option.
- `enum Level`: What a TLS option asks for, the weakest first.
- `struct TlsAsked`
- `fn is_ca_file_option(key: &str) -> bool`: Whether an option names a CA file (sslrootcert, ssl_ca and the like), by its key.
- `fn tls_asked(read: &ConnectionString) -> TlsAsked`: What the TLS options of a read string ask for, the strongest of them. rediss:// asks for verify at least.
- `fn channel_binding(read: &ConnectionString) -> Level`: What channel_binding of a read string asks for
- `enum RequireAuth`
- `fn require_auth(read: &ConnectionString) -> RequireAuth`: What require_auth of a read string asks for: nothing when it is absent or empty once; its methods when it is there once and lists methods of `AUTH_METHODS` as written, comma-separated, each once, with a "!" in front of all of them or of none; else unknown.
- `fn gss_required(read: &ConnectionString) -> bool`: Whether gssencmode of a read string is require, in any letter case and spelling, once or more.
- `struct Used`: The options that the kind uses by itself, so that the note does not name them.
- `struct Unused`
- `fn unused_options(read: &ConnectionString, used: Used) -> Unused`
- `fn unused_note(unused: &Unused) -> Option<String>`: The note on unused options, to follow the name of the variable, or `None` when there are none.
- `fn hidden_parts(text: &str, printed_forms: impl Fn(&str) -> Vec<String>) -> Vec<String>`: Every text that must be hidden for a connection string, also a broken one.
- `fn json_printed(value: &str) -> Vec<String>`: The printed forms that `hidden_parts` takes when a kind has none of its own.

### `doctor`

src/kinds/engines/doctor.js: the answers of the doctor checks of the brokered kinds: how a result of an engine becomes `ok` and a detail. A detail is short, plain, free of control characters, and never holds a secret value or a hidden form.

- `const DOCTOR_MAX_BYTES: usize`
- `struct Verdict`
- `struct Checked<'a>`: What an engine gave for a check.
- `fn shown<S: AsRef<str>>(value: &str, hidden: &[S]) -> String`: The text of a detail: every hidden text replaced, control characters and runs of spaces made one space, cut short.
- `fn hidden_of<'a>(secrets: impl IntoIterator<Item = &'a str>, forms: &[String]) -> Vec<String>`: Every secret value of the target and the forms the kind hides with them.
- `fn reason_of(failure: &str) -> Option<&'static str>`: The short reason a failure text gives, or `None`: authentication first, then a refused connection, then any other.
- `fn stopped(by_owner: bool) -> &'static str`: The answer of a call that was stopped: the time limit, or Ctrl-C.
- `fn http_verdict<S: AsRef<str>>(result: &Checked<'_>, request: &str, describe: &dyn Fn(&Value) -> Option<String>, hidden: &[S], by_owner: bool) -> Verdict`: The answer of an http check.
- `fn client_verdict<S: AsRef<str>>(result: &Checked<'_>, name: &str, describe: &dyn Fn(&str) -> Option<String>, hidden: &[S], by_owner: bool) -> Verdict`: The answer of a check run through a client program.
- `fn resp_verdict<S: AsRef<str>>(result: &Checked<'_>, hidden: &[S], by_owner: bool) -> Verdict`: The answer of the redis check.

### `file_roots`

src/kinds/engines/file-roots.js: why a file may not be read through the file roots of a target.

- `fn file_roots_refusal(label: &str, given: &str, roots: &[String], protected: Option<&[String]>, env: &Env, platform: &str) -> Option<Problem>`: Why `given` may not be read through the file roots of a target, or `None` when it may.

### `local_folder`

src/kinds/local/folder.js: which paths a command of a local target may name, and which folders may be one.

- `fn looks_secret(name: &str) -> bool`: True when one part of a path is a name that usually holds secrets.
- `fn is_inside(child: &str, parent: &str, insensitive: bool) -> bool`
- `fn realish(p: &str, platform: &str) -> Option<String>`: The real path of the deepest part of `p` that exists, plus the rest appended.
- `fn session_protected(files: &[String], env: &Env) -> Result<Vec<String>, String>`: What `start` records as protected: the files kept from local targets and its own folders, as it sees them.
- `fn clean_path(value: &str, folders: &[String], platform: &str) -> String`: PATH for a local command: absolute entries only, none inside any local target folder.
- `fn crosses_pseudo_fs(p: &str) -> bool`: True when resolving `p` follows a symbolic link whose target lies in a per-process or device file system.
- `const FOLDER_HOLDS_PROTECTED: &str`
- `fn local_folder_problem(cwd: &str, env: &Env, protected: &[String], platform: &str) -> Option<String>`: Why `cwd` may not be the folder of a local target, or `None`.
- `fn plain_values(arg: &str) -> Option<Vec<String>>`: The argument as a one-element list when a wildcard may match it, else `None`.
- `fn protected_paths(target: &Object, env: &Env, platform: &str) -> Result<Vec<String>, String>`
- `fn guarded_paths(target: &Object, folder: &str, platform: &str) -> Vec<String>`: The target's own protect entries inside `folder`, as written and by real path.
- `struct Problem`: Why something is refused.
- `struct LocalScope`: What one decision needs about the target, worked out once: its real folder, its protected locations and its protect entries.
- `fn local_scope(target: &Object, env: &Env, platform: &str) -> Result<LocalScope, String>`: An error when ksproxy's own folders cannot be worked out: then nothing may be decided.
- `fn value_problem(value: &str, target: &Object, scope: &LocalScope, secret_names: bool) -> Option<Problem>`: `None` when the value is acceptable.
- `fn is_path(word: &str, folder: &str) -> bool`: True when a word is a path: it contains "/", or it, or a part of it after = : @ , + or %, starts with "." or names an existing entry of the folder; the whole word is tested too (prod+creds).
- `fn covers<S: AsRef<str>>(entry: &str, parts: &[S], insensitive: bool) -> bool`: True when a paths entry matches the parts of a path, or the parts of one of the folders above it: docs covers docs/a.md, docs/* covers what lies below each entry of docs, ** stands for any number of parts and . for the folder.
- `fn paths_of(target: &Object) -> Option<Vec<String>>`: The paths list of a session target, its texts only, or `None` when it has none.
- `fn paths_problem(value: &str, allowed: &[String], scope: &LocalScope) -> Option<Problem>`: `None` when a value that passed `value_problem` lies inside `paths`, judged by its real path relative to the real folder.
- `fn wildcard_problem<'a>(words: impl IntoIterator<Item = &'a str>, target: &Object, scope: &mut LocalScope) -> Option<Problem>`: `None` when every wildcard-matched argument is acceptable; `words` are those of the star and then of the rest.
- `fn written_values(word: &str) -> Vec<String>`: The values that a word that a regex rule writes out can carry, after the word itself: for a short flag (-fx, not --) every tail from its third character on, since -oout may be -o out; every part of the word cut at = : @ , + and %, as `is_path` cuts it; and the text after each of those separators (--file=a=b opens a=b).
- `fn written_problem(words: &[String], target: &Object, scope: &LocalScope) -> Option<Problem>`: `None` when every word that a regex rule writes out is acceptable.
- `fn review_problem(tokens: &[String], target: &Object, scope: &mut LocalScope) -> Option<Problem>`: `None` when an unlisted command may be sent to the reviewer.

### `resp`

src/kinds/engines/resp.js: the Redis protocol spoken directly over TCP or TLS. It writes one command as an array of bulk strings, reads the server's reply with a strict incremental reader, and prints the reply as the usual client does. The bytes the server sends and the words the agent chose are both treated as hostile.

- `const MAX_DEPTH: usize`
- `struct ReplyError`: A reply the reader refuses.
- `enum Aggregate`
- `fn Aggregate::name(self) -> &'static str`
- `enum Reply`: One reply.
- `fn encode_command<S: AsRef<str>>(words: &[S]) -> Result<Vec<u8>, &'static str>`: One command as an array of bulk strings: *N, then $len (in bytes) and the word for each word.
- `struct ReplyReader`: The strict incremental reader.
- `fn ReplyReader::new(max_bytes: usize, max_depth: usize) -> Self`
- `fn ReplyReader::push(&mut self, chunk: &[u8]) -> Result<(), ReplyError>`
- `fn ReplyReader::read(&mut self) -> Result<Option<Reply>, ReplyError>`
- `fn ReplyReader::rest(&self) -> &[u8]`: The bytes after the replies read so far.
- `fn read_reply(buffer: &[u8], max_bytes: usize, max_depth: usize) -> Result<Option<(Reply, Vec<u8>)>, ReplyError>`: The first reply in `buffer` and the bytes after it, or `None` when the reply is not complete.
- `fn escape_text(text: &str) -> String`: A text as `format_reply` would print it inside a string, so that a secret can be found in the reply.
- `fn format_reply(value: &Reply, max_bytes: usize) -> String`: The reply as the usual client prints it, ending in a newline.
- `struct Answer`: What a call gives.
- `type Connect<'a> = Box<dyn FnOnce() -> Pin<Box<dyn Future<Output = io::Result<Box<dyn Duplex>>> + Send>> + Send + 'a>`: The way to the server behind a tunnel: one stream for one call.
- `struct Exchange<'a, S>`
- `async fn exchange<S: AsRef<str>>(options: Exchange<'_, S>) -> Answer`: One call: connect (TLS when the target says so, the certificate checked against the host name), AUTH when a password is set, SELECT when db is not 0, then the one command, each sent after the answer to the one before; then the socket is closed.

### `string_target`

src/kinds/engines/string-target.js: what the kinds that take a connection string from a variable (`uriEnv`) share, whatever they connect to: the rules of the entry, the stand-in host, the hidden texts as secrets, and the fixed error of a call.

- `const STAND_IN_HOST: &str`: The host that a kind checks an entry with `uriEnv` with, which names none; the target gets null there at once.
- `const NO_CONNECTION: &str`: What a call says when the secrets of a target no longer make its connection, after an open that checked them.
- `const LOGINS: [&str; 2]`: The fields that name a login, where a kind names none of its own.
- `struct UriEnv`: An entry that takes its connection string from a variable.
- `fn check_uri_env(entry: &Object, place: &str, logins: &[&str]) -> Result<Option<UriEnv>, InventoryError>`: The string of an entry that takes it from a variable, after the rules of the entry, else `None`.
- `fn hidden_entries(uri_env: &str, texts: &[String]) -> Vec<(String, String)>`: The texts to hide for the string of `uriEnv` under names that are no variable, for the secrets of the kind that runs the connection: its doctor check hides every value of its secrets.
- `fn with_target<'a>(opened: &'a Opened, target: &Object) -> Cow<'a, Opened>`: The opened entry with the filled target (`withTarget`): the entry itself when the target is the same, else a copy with it that keeps everything else, the tunnel and the live things too.

### `http`

src/kinds/engines/http.js, in the modules below.



### `http::auth`

The auth and the plain headers of an http target, of src/kinds/engines/http.js. A secret is named by its variable in every text here, never by its value.

- `type Secrets<'a> = [(&'a str, &'a str)]`: The secrets of a target, each the name of its variable and its value.
- `enum Auth`: The one way a target logs in; a target without auth has none.
- `fn Auth::of(value: &Value) -> Option<Auth>`: The `auth` object of a validated target; `None` for one of no known form.
- `fn Auth::variables(&self) -> Vec<String>`: The environment variables that it names, in a fixed order.
- `fn scheme_prefix(scheme: &str) -> String`: What goes before the key in the header of the scheme form of auth: "GenieKey " for a scheme word, the scheme as it is when it ends in "=" ("Token token="), nothing for the empty scheme, which sends the key alone.
- `fn auth_problem(auth: Option<&Auth>, secrets: &Secrets<'_>) -> Option<String>`: `None` when the secrets can be put into the auth header, else the text that skips the target.
- `fn secret_headers_problem(headers: &Secrets<'_>, secrets: &Secrets<'_>) -> Option<String>`: `None` when every variable of the secret headers holds a text that can go into a header (printable ASCII, not only spaces), else the text that skips the target.
- `fn extra_headers(plain: &Secrets<'_>, secret_headers: &Secrets<'_>, secrets: &Secrets<'_>) -> Vec<(String, String)>`: The headers of the target's plain headers and secret headers for one request, the names in lower case: the plain values, then the secret ones.
- `fn auth_header(auth: Option<&Auth>, secrets: &Secrets<'_>) -> Vec<(String, String)>`: The one auth header; none without auth.
- `fn trimmed_forms(value: &str) -> Vec<String>`: The value as it is sent, in a list: empty when that is the value itself or empty.
- `fn encoded_forms(auth: Option<&Auth>, secrets: &Secrets<'_>, more: &[String]) -> Vec<String>`: The forms of the secrets that are not a secret value as it is: the base64 credential that basic auth sends with the user name and the password each without the spaces at its ends, or the bearer token or header value as it is sent, and each value and that form as a JSON body shows it, and the forms a server may print.

### `http::decode`

The body of a reply of src/kinds/engines/http.js: decoded as `fetch` decoded it, and read up to a limit that counts the decoded bytes. A reply that stops too early gives its text, as Node gives it.

- `struct Body`: The body as text, at most the limit of bytes of it.
- `struct BodyReader`
- `fn BodyReader::new(codings: &[&str], max_bytes: usize) -> Self`: `codings` are those of Content-Encoding in lower case, in the order they were applied.
- `fn BodyReader::push(&mut self, chunk: &[u8], halt: &dyn Fn() -> bool) -> bool`: Decodes one piece as it came.
- `fn BodyReader::broke(&mut self)`: The stream of the reply broke: what was read stays.
- `fn BodyReader::finish(mut self) -> Body`: The text of what was read.

### `http::header_name`

The header name that the header form of auth uses, of src/kinds/engines/http.js.

- `fn header_name_problem(name: &Value) -> Option<String>`: Why `name` may not be the header of a login: letters, digits and "-", never one ksproxy sets itself, and never one that makes a server act on another method, path or host than the rule allowed.
- `fn header_name_warnings(name: &str, field: &str) -> Vec<String>`: The warning for a header name of auth that ksproxy or the server reads for another purpose than a login and that `header_name_problem` lets through: none or one text, by field.

### `http::hide`

`hideSecrets` of src/kinds/engines/http.js: every place of a text that a secret covers, hidden.

- `fn hide_secrets<S: AsRef<str>>(text: &str, values: &[S], lines: bool) -> String`: Every occurrence of every value is found in the text as it came, also where two overlap, and each run of covered characters becomes one `[hidden]`; two occurrences that only touch give two.

### `http::matching`

How the rules of the http engine match a request, of src/kinds/engines/http.js: which words a rule names, the checks that a rule passes only by naming what they test, and the decision.
- `const METHOD_OVERRIDES: [&str; 4]`: Query names that many web frameworks read as the method of the request: a rule that allows a POST could send a DELETE.
- `fn match_request_named(words: &[String], rule: &str, options: RequestOptions, way: usize) -> Option<Vec<bool>>`: Whether a rule matches the words of a request, and which words it names.
- `fn match_request_rule(words: &[String], rule: &str, options: RequestOptions) -> bool`: Whether a rule matches the words of a request.
- `fn rule_endings(rule: Option<&str>, options: RequestOptions) -> Option<Split>`: The +key: and +query: names of a rule that matched.
- `struct Checked`: A refusal of a check.
- `fn not_named(what: impl Into<String>, short: impl Into<String>) -> Checked`: A refusal that a rule can pass: what it refuses, and the reason that ends in `NOT_NAMED`.
- `fn request_refusal(request: &Request, named: &[bool], queries: &[String]) -> Option<Checked>`: The checks of the reader that a rule passes by naming what they test.
- `type Check<'a> = dyn Fn(&Request, &[String], &[bool], Option<&str>) -> Option<Checked> + 'a`: The check of a kind: the request, its words, which of them are named, and the rule that names them.
- `fn decide_request(request: &Request, allow: &Allow, check: &Check<'_>, options: RequestOptions) -> Decision`: The decision of a request on the http engine: the decision of the allow list with the check of the kind, every way of a regex rule included.

### `http::proxy`

The proxy of the environment, of src/kinds/engines/http.js: how NO_PROXY is read.

- `fn widen_no_proxy(value: &str) -> String`: A NO_PROXY value as `fetch` read it, for the matching of Node: the entries split on commas and white space, the empty ones dropped, each with its forms, joined by commas.

### `http::reason`

`reachReason` of src/kinds/engines/http.js: why a request got no reply, from a fixed list and chosen by the code of the error only, never by its message, which may hold a header value. For the doctor checks and the MCP client.

- `fn reach_reason(code: &str) -> Option<&'static str>`: The fixed reason for a code of a failed request, or `None` when the code is not in the list.

### `http::request`

The strict reader of a request of src/kinds/engines/http.js, and the words of it that rules and a reviewer see. Every field of the request is treated as hostile.
- `const METHODS: [&str; 6]`: The methods that need no rule to name them; a rule that names another method allows it.
- `const BODY_WORD: &str`
- `const MAX_PATH_BYTES: usize`
- `const MAX_BODY_BYTES: usize`
- `const MAX_QUERY_NAMES: usize`
- `struct Refusal`: A request that is refused: the text the agent gets, and its short form for the log.
- `struct Request`: A request that passed the reader: the segments of the path as written, the query in the order given, and the body as the JSON text that is sent.
- `struct RequestOptions`: What a kind of target opts in to, as the options of the JavaScript functions.
- `fn read_request(input: &Value, options: RequestOptions) -> Result<Request, Refusal>`: The reader.
- `fn request_words(request: &Request) -> Vec<String>`: The method, one word per path segment written with its leading slash, then +body when a body is sent.
- `fn review_words(request: &Request) -> Vec<String>`: The words a reviewer sees: those of `request_words`, then one word per query name, a question mark and the name and value encoded as they are sent.

### `http::rule`

How a word rule of the http engine is split, and what is wrong with a rule that cannot be.
- `struct Split`: A word rule split as a request is: the words of the method and the path, whether it ends in +body, and the names of its +key: and +query: endings.
- `fn split_rule(rule: &str, options: RequestOptions) -> Option<Split>`: The rule split, or `None` when it is not a rule.
- `fn rule_problem(rule: &str, form: &str, options: RequestOptions) -> Option<String>`: `None` when a word rule is good, else the text of the inventory error: the problem of the rule, or `form`, the kind's text for a rule that is not a method and a path.
- `fn ending_problem(split: &Split, key: &dyn Fn(&str) -> bool, keys_text: &str, query_names: &[&str]) -> Option<String>`: A +key: or +query: ending of a split rule that names nothing the kind refuses, as the text of the inventory error.

### `http::tcp`

The one way to open a TCP connection, for every part of ksproxy: the addresses of a name are tried as Node tries them (autoSelectFamily), so that a dead first address does not hold the call until the system gives up. Open no TCP connection with `TcpStream::connect` of a name elsewhere.

- `fn code_of(error: &io::Error) -> Option<&'static str>`: The code of a failed connection, as Node names it: for the fixed reason of the doctor checks.
- `async fn connect_tcp(host: &str, port: u16) -> io::Result<TcpStream>`: A connection to `host`, a name or an address, at `port`.

### `http::tls`

The one place that makes a TLS connection, so that the package for it is named nowhere else.

- `async fn connect(_stream: Box<dyn Duplex>, _host: &str) -> io::Result<Box<dyn Duplex>>`: The handshake over `stream`, with the certificate checked against `host`.

### `file_limits`

What a word of a command may not reach (`limitsChecker` of src/secret-file.js), for the kinds that start a program here.

- `enum Reach`: What a word reaches.
- `fn Reach::as_str(self) -> &'static str`: The word of the JavaScript.
- `struct LimitsChecker`: The checker of the words of one command.
- `fn LimitsChecker::new(from: &str, env: &Env, relative: bool, parents: bool) -> Result<LimitsChecker, String>`: `from`: the folder that the program runs in.
- `fn LimitsChecker::check(&mut self, word: &str) -> Option<Reach>`: What the word reaches, or None.

### `trust`

Reading a file of ksproxy's own with a limit; the certificates are not ported yet.

- `const MAX_FILE_BYTES: u64`: The most bytes that is read from a file of ksproxy's own: the inventory, the inventory of another project, the TLS files of expose and the extra CA files.
- `struct FileProblem`: Why a file is not read, as a refusal says it after the file's name.
- `enum ReadError`: Why `read_limited_file` gave no bytes.
- `fn ReadError::message(&self, file: &str) -> String`: The message of the error that the JavaScript throws for `file`.
- `fn read_limited_file(file: &str, pipes: bool, max_bytes: u64) -> Result<Vec<u8>, ReadError>`: The bytes of a file.
- `trust::CaFile { written, path }`, `trust::apply_extra_cas(files, env, say)` -> `Option<Trusted>` (it adds them to the TLS connections of the process, once; no part calls `http::tls::add_extra_cas` itself); `trust::write_bundle(dir, trusted)`, `trust::remove_bundle(dir)`, `trust::read_extra_cas`, `trust::trust_lines`, `trust::has_expired`, `trust::bundle_text`.

### `broker`

What both sides of the call socket use (src/broker.js); the server and `askCall` are the part wire.

- `const MAX_ANSWER_BYTES: usize`: The longest answer line of a brokered call.
- `struct Answer`: The answer of a call, as the line of the socket holds it.
- `struct CallAnswer`: What `askCall` gives.
- `struct NotSent`: Why a call was not sent, for the audit log.
- `fn call_refusal(why: &str, target: Option<(&str, &str)>) -> Answer`: `REFUSED (<word> <name>): <why>`, or without the brackets when no target is known.
- `fn answer_bytes(answer: &Answer) -> usize`: The bytes of the line that holds the answer.
- `async fn call_socket_open(socket: &str) -> bool`: Whether something listens on the socket.

### `projects`

The folders of the projects and the live sessions.

- `struct FileNames`: The names of the project files, sorted, and why the folder could not be read.
- `fn project_file_names(env: &Env) -> FileNames`: The names of the files `projects/NAME.json` whose NAME is a project name, but not `default`, which means `inventory.json`.
- `fn project_names(env: &Env) -> (Vec<Option<String>>, Option<String>)`: The projects that have an inventory file, None (the default) first when `inventory.json` exists, and why the folder could not be read.
- `fn is_project_folder(env: &Env, project: Option<&str>) -> bool`: Whether a project is the default, None, or has a state folder of its own: a folder itself, never a link.
- `fn project_folders(env: &Env) -> Vec<String>`: The projects that have a state folder, sorted.
- `struct LiveSession`: A live session, with the environment of its project.
- `fn live_sessions(env: &Env) -> Vec<LiveSession>`: Every live session: the default first, then each project that has a state folder.

### `credentials`

`credentialRefs` of src/credentials.js and `checkSource`: `take` an entry, check it, `restore` the references in what the kind gave, `rename` the texts of a refusal.

- `enum Source`: Where the value of a reference comes from.
- `fn check_source(raw: &Value, at: &str, holds: &str) -> Checked<Source>`: The check of a source object
- `struct Reference`: What a reference stands for.
- `struct CredentialRefs`: The references of one inventory.
- `struct Taken`: What `take` gives.
- `fn CredentialRefs::new(commands: Vec<String>) -> Self`
- `fn CredentialRefs::take(&mut self, kind: &str, raw: &Object, place: &str, about: &str) -> Checked<Taken>`: Takes one entry of a kind (or a reviewer, kind "reviewer"); `place` starts its messages and `about` is the name that a lookup gives for it.
- `fn CredentialRefs::keep(&mut self, id: &str, warnings: Vec<String>)`: Keeps the warnings of an entry under `id`.
- `fn Taken::restore(&self, checked: &mut Object, route: bool)`: Puts the references where the kind kept the placeholders, in the object that it gave; `route` is true for the route that `checkTunnel` gave, else a tunnel is what stands under the key `tunnel`.
- `fn Taken::rename(&self, error: InventoryError) -> InventoryError`: The text of a refusal of the kind, with the keys of `credentials` in place of the fields that they filled.

### Small functions that were added

- `paths::random_bytes(bytes: usize) -> io::Result<Vec<u8>>`: the random source of the system, for a key, a token or a name (`randomBytes`); `paths::random_hex` gives them as hex. No part writes its own.
- `checks::check_service_url(value: &Value, at: &str) -> Checked<String>`: the `href` of a service URL.
- `checks::shown_address(href) -> Option<String>` (None for no URL), `checks::query_values`, `checks::address_hidden`.
- `rules_id::sha256(data: &[u8]) -> Result<[u8; 32], &'static str>`: always Ok; use it for a hash. Only `token.rs` of wire keeps `sha2` itself (it cannot fail there).

- `rules_id::rules_id(kind: &str, allow: Option<&Value>, block: Option<&Value>) -> Option<String>` and `rules_id::target_rules_id(kind: &str, target: &Object) -> Option<String>`: the `rulesVersion` of an entry. Always Some (None was the answer while SHA-256 was missing; code written for None keeps working).
- `rules_id::rules_id_text(kind, allow, block) -> String`: what is hashed.

### `password_login`

The lookup before a login with a saved password, for a connection that `start` does not open as a target.

- `struct Found`: The value of a secret and where it came from (`env`, `store`, `typed`, ...), for `way_out_of`.
- `struct NotFound`: Why a lookup has no value.
- `enum Next`: What a login with a saved password does next.
- `struct LookUp<'a>`: What a login is looked up for.
- `async fn look_up_login(with: LookUp<'_>, value: impl Future<Output = Result<Found, NotFound>>) -> Next`: First the memory of the run (a server that refused the value, an ssh too old), then the value, whose error is the failure as it is, then a stop.

- `exec::signal_name(signal: i32) -> Option<&'static str>`: the name of a signal that can end a program.

## Wave 2

The four parts `web`, `start`, `screen` and `commands`, and the program. Each may use those before it (`web` < `start` < `screen` < `commands` < `ksproxy`) and all of wave 1. What one part takes from another is below, and stands in the code with `todo!()` bodies. A part fills its bodies, adds what it needs inside its crate, and takes out the `#![allow(unused_variables, dead_code)]` of its `lib.rs`. **A signature that another part uses changes only through the main session.** Adding a private field, a method or a module is the part's own business.

Each part may add to its crate what its tests replace (the `host.*` of the JavaScript tests), beside these signatures, never in place of them.

### Where each file of `src/` is

The files of wave 1:

| Crate | Files of `src/` |
| --- | --- |
| `ksp-base` | allowlist, audit, block, checks, exec, json-place, opening-line, paths, rules-id, self, server-change, session, spans, started, text, trust; `kinds/command/block-words.js`, `kinds/engines/` (command, connection-string, doctor, file-roots, http, resp, string-target), `kinds/local/folder.js`, `kinds/shared.js` |
| `ksp-ssh`, `ksp-kube`, `ksp-http`, `ksp-sql`, `ksp-data`, `ksp-mcpkind`, `ksp-local` | the other files of `kinds/`, and `ssh-askpass.js` (ssh) |
| `ksp-secrets` | credentials, keychain, secret-command, secret-file, secret-sources, terminal, vault-access, vault |
| `ksp-inventory` | doctor-folder, inventory-access, inventory, portforward, projects, raw-inventory, select |
| `ksp-wire` | broker, control, listen-status, listen, listener-lines, log-follow, log-format, log-read, review, token |
| `ksp-agent` | agent-md, all-projects, expose, mcp-all, mcp, session-tools, tools |

The others:

| File of `src/` | Crate and module |
| --- | --- |
| `web/main.js`, `web/page-process.js` | `ksp_web::page` |
| `web/process.js` | `ksp_web::process` |
| `web/data.js`, `fields.js`, `lines.js`, `project-lines.js`, `read.js`, `server.js`, `state.js`, `tally.js`, `tester-route.js` | `ksp_web`, a module of the same name (`project_lines`, `tester_route`) |
| the lock of the page (no file of its own in Node) | `ksp_web::lock` |
| `web/page/` | not ported: its files go into the program unchanged (`include_bytes!`) |
| `rules-history.js` | `ksp_web::rules_history` |
| `start.js` | `ksp_start`: `start`; `open`, `targets`, `routes`, `askpass` for what others take from it; the control socket and the order of a reconnect in `reconnect` |
| `start-many.js` | `ksp_start::many`; `loadProject`, `runningSession`, `notRunning`, `servedEnvs`, `nameOf` in `targets` |
| `start-live.js`, `start-table.js` | `ksp_start::live`, `ksp_start::table` |
| `reconnect-cli.js` | `ksp_start::reconnect_cli` |
| `owner-ports.js` | `ksp_start::owner_ports`: `start.js` and `start-many.js` use it, and `start` cannot use `commands` |
| `rule-tester.js` | `ksp_start::rule_tester` |
| `start-screen/boxes.js`, `connect.js`, `keys.js`, `places.js`, `state.js`, `term.js`, `view.js` | `ksp_screen`, a module of the same name |
| `start-screen/index.js` | `ksp_screen` (`lib.rs`) |
| `cli.js` (with `namesFlag`, `manyProjectsProblem` of `start.js`, which only the command line uses) | `ksp_commands::cli` |
| `doctor.js`, `portforward-cli.js`, `validate.js`, `secrets-cli.js`, `expose-cli.js` | `ksp_commands`, a module of the same name (`portforward_cli`, `secrets_cli`, `expose_cli`) |
| `entry.js`, `bin/ksproxy.js` | the crate `ksproxy` |
| `kinds/index.js` | `ksp_kinds::all()`, which `ksproxy` calls; the parts get `Kinds` as an argument (`ksp-kinds` is a dev-dependency of theirs) |
| `self.js` | `ksp_base::self_part`, and `ksproxy` |

`trustCas` of `start.js` is `ksp_base::trust::apply_extra_cas`. `tlsModule`, `BIN_PATH` and `ownFile` have no form: the program is one file (`std::env::current_exe`).

### What all four hold to

- **`start` serves the program's own socket alone.** There is no `start --listen`; `ksproxy expose` is a process of its own that reaches the running starts through their sockets.
- **The call socket.** The handler that `start` gives to `ksp_wire::broker::start_call_server` only calls `ksp_agent::tools::answer_call`; the list of open targets and the reviewer go in as its two functions (`open`, `BrokerContext::review`).
- **The reviewed targets** are one `ksp_wire::review::ReviewTargets` (`Arc<Mutex<HashMap<"kind:name", ReviewTarget>>>`), which a reconnect changes.
- **The runtime** has several threads: `decide` runs in `block_in_place`. At the end it goes by `shutdown_timeout`: scrypt can run up to about 2 s after a stop on a blocking thread.
- **Before the runtime ends** every `Routes` is closed with an awaited `close_all`: a dropped task closes nothing. The handlers of the call server are tasks of their own and `CallServer::close` does not wait for them (as Node): `start` waits for its calls itself (`ksp_agent::tools::Running`). `close` ends the connections first, then the calls.
- **`every_credential` gives an error** (a file waits, or cannot be read): `start`, `doctor`, `portforward`, `validate` and `reconnect` make no `SecretSources` and no `VaultAccess`, so no credential command and no keychain program runs.
- **`beforeStore`** of the secrets is the caller's: once, before the first read of the store, and its failure stops that read. Private files of secrets stay after a kill until the next start removes them (`ksp_secrets::secret_file::remove_secret_files`).
- **The routes.** `ksp_start::routes::SshHosts` is `ksp_ssh::shared::SharedMasters` (made with what `start` gives in Node: `Access`, `Passwords`) behind `ksp_kube::routes::Masters`; `ksp_kube::routes::KubeForwards` serves the clusters.
- **The terminal.** `interrupt` of `Input::terminal` is what a Ctrl-C at a question does to the program: there is no SIGINT by itself while a question is open. `turn.ended()` tells a hidden block that a stop came. One `Input` per process (above).
- **`ksp_wire`:** `ask_control` takes a closure that gives false to stop, and answers `Asked::End(well)`, `Refused` or `Closed`. A `Follower` has its own thread; `stop()` blocks (`spawn_blocking` or `block_in_place`), is never called from `on_entry`, and its drop does not wait. `Listener::start`: the handle gets `Handed { message, env, origin, stop, .. }`, `on_event` gives a `Result`; Node gives the close 2 s.
- **An mcp call that is out of time** answers up to 0.5 s after its limit: a limit around it leaves room.
- **Programs and ports.** Every child process is started by `started::spawn_alone`, and every look whether a port is free goes through `started::port_is_held`. Who holds that lock takes no other one and awaits nothing.
- **No cycle of `Arc` keeps a run alive.** `ClusterOf` holds the slots, the slots their tunnels, those an `Arc<Routes>`, and that its `ClusterOf`; `PortsSetup::changed` and `OwnerPorts`; `Registered::reconnect`, which the screen holds, and `Host::screen`. Each would keep secrets, the store or programs after a dropped `start`. So a closure given to `Routes`, `OwnerPorts` or the screen holds the state of `start` by `Weak`; `ScreenHost::close` also forgets every `Registered`; `commands` calls `ksp_ssh::route_master_stderr(None)` on every way out. A `TunnelControl` that `ksp_agent::tools::keep_tunnel` keeps stays until the next `keep_tunnel`: it holds the `Routes` by `Weak`.
- **Drop.** Every type that holds a program, a socket, a file, a secret or a place in a list cleans up when it is dropped: a future can be dropped half way (an early `?`, a `select!`, a stop).
- **One log entry for each call,** in every way a call can end. No profile sets `panic = "abort"`: `answer_call` catches a panic and still writes it. The program's panic hook prints a fixed text, never the payload.
- **JSON and text:** `js::parse`, `js::stringify` and the other helpers of `js`; no derived `Debug` on a type with a secret.
- **`expose`:** `CallContext`, `BrokerContext`, `OneProject` and `AllProjects` get `key_file` (`ksp_wire::listen_status::key_file`); the handler of its listener uses `How::listener(origin, stop)` and `Served { env, only }`. `--all-projects --all` gives `only: None`, as `filterOf` does in Node, not `exposed_of(None, ..)`.

### `ksp-web`

| Type or function | Owner, caller | When it is dropped |
| --- | --- | --- |
| `rules_history::*` | `start` writes and reads (rule test), `screen` and `commands` read through `rule_lookup` | nothing held |
| `fields::{Item, fields_of, rules_of}` | the box of a target of `screen`, the lines of the page | nothing held |
| `process::{open_page, Page, PageEvent}` | `start` (`--view`), one page per start process | `Page` kills the process and closes its pipes, without waiting; a dropped `open_page` does too |
| `page::run_page` | `ksproxy`, in the page process | ends with its standard input |

**The lock of the page** (`ksp_web::lock`; the trial on the branch `rust-lock`, `rust/trials/lock/page/`, has a working form). The page listens first, then locks itself, then reads. Under the lock it reads only `inventory.json` and `projects/` of the configuration folder and `session/`, `logs/`, `p/` and `listen/` of the state folder, a folder made later too; it writes nothing and starts no program and no process; of the network it keeps its own port and the control sockets of the running starts (`s/`, `p/NAME/s/`), and it can ask whether a process lives (signal 0). Linux: `landlock` for files, network and signals, `seccompiler` for no new process or program, nothing opened for writing and no socket but a local one. macOS: `sandbox_init` with a profile of its own that begins with `(deny default)`, declared as an `extern` function (no package). The 64 MB of Node's heap limit are a counter in the allocator, which `run_page` switches on. Without the lock there is no page: the reasons are those of `src/web/process.js`. What Linux does with an `inventory.json` that an editor replaced is decided in `ksp_web::lock` alone, so no signature hangs on it.

The lines between `start` and the page are the JSON of Node: `{project}`, `{ended}`, `{secrets}`, `{remembered}`, `{stopping}`, `{tested}` to it, `{ready}` (inside `open_page`) and `{test}` from it.

```rust
// ksp_web::rules_history
pub struct RuleSet {
    pub allow: Value,
    pub block: Value,
    pub ts: String,
    pub version: String,
}

pub fn record_rules(kinds: &Kinds, env: &Env, inventory: &Inventory, version: &str) -> Result<usize, String>;

pub fn rules_at(kinds: &Kinds, env: &Env, kind: &str, name: &str, v: &str) -> Option<RuleSet>;

pub fn rule_text_at(kinds: &Kinds, env: &Env, kind: &str, name: &str, v: &str, rule_at: &str) -> Option<String>;

pub fn rule_lookup(kinds: Arc<Kinds>, env: &Env) -> RuleFinder;

// ksp_web::fields
pub struct Item {
    pub kind: String,
    pub target: Option<Object>,
    pub raw: Option<Object>,
    pub forward: Option<String>,
}

pub struct Field {
    pub name: String,
    pub value: String,
}

pub struct RuleLines {
    pub allow: Vec<String>,
    pub block: Vec<String>,
}

pub fn fields_of(item: &Item) -> Vec<Field>;

pub fn rules_of(item: &Item) -> Option<RuleLines>;

// ksp_web::process
pub enum PageEvent {
    Line(Object),
    Ended,
}

pub struct Page(());

impl Page {
    pub fn address(&self) -> &str;

    pub fn send(&self, line: &Value);
}

pub async fn open_page(env: &Env, stop: Option<Stop>) -> Result<(Page, mpsc::Receiver<PageEvent>), String>;

// ksp_web::page
pub fn run_page(env: Env, kinds: Kinds) -> i32;
```

### `ksp-start`

| Type or function | Owner, caller | When it is dropped |
| --- | --- | --- |
| `start`, `start_many`, `Host`, `StartOptions`, `Plan` | `commands` (`cli`) | a dropped `start` closes what it opened as far as it can without waiting; the command line always awaits it |
| `reconnect_command` | `commands` | nothing held |
| `Io`, `Stream` | made by the program or a test; everyone who writes | nothing held |
| `ProcessSignals` | one per command; `screen` and the terminal send into it | the last clone gives the `started::Claim` back |
| `Input` | one per process; `start`, `screen`, `commands` | each reader ends its own reading; see below |
| `Rows`, `Sink` | `start` writes; `screen` attaches its sink; `commands` passes `screen.rows()` on | `Rows` keeps the sink until `detach` |
| `ScreenHost`, `Registered` | `screen` implements, `start` calls | `close` gives the terminal back |
| `StartTable` | `start`, `portforward` | `close` frees every wait |
| `Reply` | `start` calls it, `screen` or the control socket takes it | nothing held |
| `choose_targets`, `Picker`, `load_project` and the other functions of `targets` | `start`, `doctor`, `portforward`, `expose`, `validate` | the picker takes its raw mode back |
| `route_masters`, `Routes`, `Logins` | `start`, `doctor`, `portforward` | **nothing is closed by a drop of a task: await `close_all`** |
| `open_askpass`, `AskpassRun` | `start`, `doctor`, `portforward` | the socket and the program file of the helper go, its connections end |
| `open_target`, `OpenedTarget` | `start`, `doctor` | `OpenedTarget` without `close`: the forced close (`on_close_timeout`, the tunnel, the private files). It alone closes; calls hold `Arc<Opened>` |
| `OwnerPorts` | `start`, `portforward` | every listener and joined connection ends |

```rust
// ksp_start::start
pub struct StartOptions {
    pub all: bool,
    pub verbose: bool,
    pub web: bool,
    pub named: Named,
    pub log_format: Option<Format>,
}

#[non_exhaustive]
pub struct Host {
    pub kinds: Arc<Kinds>,
    pub io: Io,
    pub input: Input,
    pub signals: ProcessSignals,
    pub screen: Option<Arc<dyn ScreenHost>>,
    pub rows: Option<Rows>,
    pub terminal: Option<Arc<dyn OwnerTerminal>>,
    pub extra_ca_files: Vec<CaFile>,
}

impl Host {
    pub fn new(kinds: Arc<Kinds>, io: Io, input: Input, signals: ProcessSignals) -> Host;
}

pub async fn start(options: StartOptions, env: Env, host: Host) -> Result<i32, String>;

// ksp_start::many
pub struct Plan {
    pub projects: Vec<Option<String>>,
    pub every_project: bool,
    pub options: StartOptions,
}

pub async fn start_many(plan: Plan, env: Env, host: Host) -> Result<i32, String>;

// ksp_start::reconnect_cli
pub const RECONNECT_USAGE: &str = "usage: ksproxy reconnect [--project NAME] TARGET";

pub struct Reconnect<'a> {
    pub project: Option<&'a str>,
    pub named: bool,
    pub rest: &'a [String],
}

pub async fn reconnect_command(kinds: &Kinds, taken: Reconnect<'_>, env: &Env, io: &Io) -> Result<i32, String>;

// ksp_start::io
pub trait Stream: Send + Sync {
    fn write(&self, text: &str) -> std::io::Result<()>;
    fn is_tty(&self) -> bool;
    fn columns(&self) -> Option<u64>;
    fn rows(&self) -> Option<u64>;
    fn device(&self) -> Option<u64>;
}

pub struct Io {
    pub stdout: Arc<dyn Stream>,
    pub stderr: Arc<dyn Stream>,
}

impl Io {
    pub fn own() -> Io;
}

// ksp_start::signals
pub enum Signal {
    Interrupt,
    Terminate,
    HangUp,
    Resize,
    Continue,
}

pub struct ProcessSignals(Arc<()>);

impl ProcessSignals {
    pub fn listen() -> std::io::Result<ProcessSignals>;

    pub fn subscribe(&self) -> broadcast::Receiver<Signal>;

    pub fn send(&self, signal: Signal);

    pub fn interrupt(&self) -> Interrupt;
}

// ksp_start::input
pub type Interrupt = Arc<dyn Fn() + Send + Sync>;

pub struct Input(Arc<()>);

impl Input {
    pub fn own() -> Input;

    pub fn from_fd(fd: RawFd) -> Input;

    pub fn is_tty(&self) -> bool;

    pub fn console(&self, io: &Io, interrupt: Interrupt) -> Arc<dyn Console>;

    pub fn terminal(&self, io: &Io, interrupt: Interrupt) -> Arc<dyn OwnerTerminal>;

    pub fn chunks(&self) -> Chunks;

    pub fn keys(&self) -> std::io::Result<Box<dyn Keys>>;
}

// ksp_start::live
pub enum Which {
    Stdout,
    Stderr,
}

pub struct RowInfo {
    pub id: Option<u64>,
    pub entry: Option<Object>,
    pub said: Option<Object>,
    pub project: Option<String>,
    pub stream: Which,
}

pub struct Started {
    pub call_id: String,
    pub id: u64,
    pub text: String,
    pub ts: Option<String>,
}

pub struct Slot {
    pub id: u64,
    pub ts: Option<String>,
    pub replace: Box<dyn FnOnce(&str) -> bool + Send>,
}

pub trait Sink: Send + Sync {
    fn text(&self, name: Which, text: &str, whole: bool);
    fn started(&self, row: Started);
    fn take(&self, call_id: &str) -> Option<Slot>;
}

pub type Observe = Arc<dyn Fn(RowInfo) + Send + Sync>;

pub struct Rows(Arc<()>);

impl Rows {
    pub fn new(io: &Io, env: &Env, signals: &ProcessSignals, observe: Option<Observe>) -> Rows;

    pub(crate) fn is_terminal(&self, name: Which) -> bool;

    pub(crate) fn record(&self, row: RowInfo);

    pub(crate) fn text(&self, name: Which, text: &str);

    pub(crate) fn started(&self, name: Which, row: Started);

    pub(crate) fn take(&self, call_id: &str) -> Option<Slot>;

    pub fn id(&self) -> u64;

    pub fn attach(&self, sink: Arc<dyn Sink>);

    pub fn detach(&self);

    pub fn guard(&self, terminal: Arc<dyn OwnerTerminal>) -> Arc<dyn OwnerTerminal>;

    pub fn stream(&self, name: Which) -> Arc<dyn Stream>;
}

// ksp_start::screen_host
pub type Reply = Arc<dyn Fn(&Message) -> bool + Send + Sync>;

pub type Reconnect = Arc<dyn Fn(String, Reply) -> Boxed<'static, bool> + Send + Sync>;

pub type ItemOf = Arc<dyn Fn(&str) -> Option<Item> + Send + Sync>;

pub struct Registered {
    pub project: Option<String>,
    pub reconnect: Reconnect,
    pub vault: Arc<VaultAccess>,
    pub rule_text: RuleFinder,
    pub item: ItemOf,
}

pub enum Connect {
    Web(String),
    WebEnded,
    Local(String),
}

pub trait ScreenHost: Send + Sync {
    fn targets(&self, chosen: &[ChosenName]);
    fn register(&self, project: Registered);
    fn connect(&self, part: Connect);
    fn open(&self) -> Result<(), String>;
    fn close(&self);
}

// ksp_start::table
pub struct ChosenName {
    pub project: Option<String>,
    pub target: String,
    pub kind: String,
    pub description: Option<String>,
}

pub fn shown_description(description: Option<&str>) -> String;

pub struct StartTable(Arc<()>);

impl StartTable {
    pub fn new(targets: &[ChosenName], projects: &[Option<String>], several: bool) -> StartTable;

    pub fn running(&self) -> bool;

    pub fn header(&self, width: Option<usize>) -> Option<String>;

    pub fn row(&self, entry: &Object, project: Option<&str>, width: Option<usize>, color: bool) -> String;

    pub(crate) fn said(
        &self,
        kind: &str,
        target: &str,
        text: &str,
        project: Option<&str>,
        width: Option<usize>,
    ) -> String;

    pub fn finish<'a>(&'a self, project: Option<&'a str>, write: &'a (dyn Fn(&str) + Send + Sync)) -> Boxed<'a, ()>;

    pub fn close(&self);
}

// ksp_start::targets
pub struct Named {
    pub kinds: BTreeMap<String, Vec<String>>,
    pub ports: Option<Vec<String>>,
}

pub struct Selection {
    pub targets: Vec<(Arc<dyn Kind>, Object)>,
    pub ports: Vec<OwnerForward>,
}

pub trait Picker: Send + Sync {
    fn pick<'a>(&'a self, title: &'a str, items: &'a [Item]) -> Boxed<'a, Result<Option<Vec<usize>>, String>>;
}

pub fn picker(input: &Input, io: &Io, signals: &ProcessSignals) -> Arc<dyn Picker>;

pub async fn choose_targets(
    kinds: &Kinds,
    inventory: &Inventory,
    all: bool,
    named: &Named,
    picker: Option<&dyn Picker>,
) -> Result<Selection, String>;

pub fn chosen_names(project: Option<&str>, selection: &Selection) -> Vec<ChosenName>;

pub enum NotLoaded {
    Inventory(String),
    Other(String),
}

pub fn load_project(kinds: &Kinds, project: Option<&str>, env: &Env) -> Result<Inventory, NotLoaded>;

pub fn running_session(project: Option<&str>, env: &Env) -> Option<Value>;

pub fn not_running(
    projects: &[Option<String>],
    env: &Env,
    on_running: &mut dyn FnMut(Option<&str>, i64),
) -> Vec<Option<String>>;

pub fn served_envs(
    kinds: &Kinds,
    projects: &[Option<String>],
    inventories: &[&Inventory],
    env: &Env,
) -> HashMap<Option<String>, Env>;

pub fn name_of(project: Option<&str>) -> &str;

pub fn without_variables(env: &Env, names: &[String]) -> Env;

pub const EVERY_RUNNING: &str = "every project is already running";

// ksp_start::routes
pub type RouteList = Vec<(String, Object)>;

pub struct SshHosts(SharedMasters);

impl Masters for SshHosts;

pub type Routes = RouteMasters<SshHosts>;

pub type SayLabelled = Arc<dyn Fn(&str, &str) + Send + Sync>;

pub type LoginLookup = Arc<dyn Fn(&str, &str) -> Boxed<'static, Result<Found, NotFound>> + Send + Sync>;

pub struct Logins {
    pub lookup: Option<LoginLookup>,
    pub remember: Option<Arc<SecretSources>>,
    pub private_files: Option<Arc<dyn SecretFiles>>,
    pub askpass: Arc<dyn Fn() -> Option<Arc<dyn Askpass>> + Send + Sync>,
    pub say: SayLabelled,
    pub stopped: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl ksp_ssh::shared::Access for Logins;

impl ksp_ssh::shared::Passwords for Logins;

impl ksp_kube::routes::Access for Logins;

impl ksp_kube::routes::Passwords for Logins;

pub struct RoutesSetup {
    pub env: Env,
    pub session_dir: String,
    pub logins: Option<Arc<Logins>>,
    pub routes: RouteList,
    pub cluster: ksp_kube::routes::ClusterOf,
    pub stop: Option<Stop>,
    pub own_tunnel: bool,
    pub start_ms: Option<u64>,
}

pub fn route_masters(setup: RoutesSetup) -> Routes;

pub fn routes_of(kinds: &Kinds, inventory: &Inventory, selection: &Selection) -> RouteList;

pub fn clusters_of(inventory: &Inventory, routes: &RouteList) -> Vec<Object>;

pub fn check_route_sockets(routes: &RouteList, masters: &Routes) -> Result<(), String>;

pub async fn open_first_servers(routes: &RouteList, masters: &Routes, stopped: &(dyn Fn() -> bool + Send + Sync));

// ksp_start::askpass
pub struct AskpassWanted<'a> {
    pub env: &'a Env,
    pub session_dir: &'a str,
    pub terminal: Arc<dyn OwnerTerminal>,
    pub selection: &'a Selection,
    pub routes: &'a RouteList,
    pub clusters: &'a [Object],
}

pub struct AskpassRun(());

impl AskpassRun {
    pub fn askpass(&self) -> Arc<dyn Askpass>;

    pub async fn close(&self);
}

pub async fn open_askpass(wanted: AskpassWanted<'_>) -> Result<Option<AskpassRun>, String>;

// ksp_start::open
pub type Lookup = Arc<dyn Fn(&str) -> Boxed<'static, Result<Found, NotFound>> + Send + Sync>;

pub type Prepared = BTreeMap<String, Value>;

pub fn prepare_targets(kinds: &Kinds, selection: &Selection, env: &Env) -> Result<Prepared, String>;

pub type CountEntries = dyn Fn(&Arc<Opened>) -> Vec<Arc<Opened>> + Send + Sync;

#[non_exhaustive]
pub struct TargetContext {
    pub env: Env,
    pub session_dir: String,
    pub private_files: Option<Arc<PrivateFiles>>,
    pub secret_files: Vec<String>,
    pub secret_files_problem: Option<String>,
    pub extra_ca_bundle: Option<String>,
    pub prepared: Option<Value>,
    pub stop: Stop,
    pub say: Say,
    pub login: Option<LoginCtx>,
    pub askpass: Option<Arc<dyn Askpass>>,
    pub on_refused: Option<Hook>,
    pub reconnect: bool,
    pub verbose: bool,
    pub in_screen: bool,
}

impl TargetContext {
    pub fn new(env: Env, session_dir: String, stop: Stop, say: Say) -> TargetContext;
}

pub struct TunnelWanted {
    pub route: Object,
    pub masters: Arc<Routes>,
    pub step: Option<Duration>,
}

#[non_exhaustive]
pub struct OpenRequest<'a> {
    pub kind: Arc<dyn Kind>,
    pub target: &'a Object,
    pub context: TargetContext,
    pub lookup: Lookup,
    pub on_secrets: Option<&'a (dyn Fn(&Env) + Send + Sync)>,
    pub ports: &'a UsedPorts,
    pub tunnel: Option<TunnelWanted>,
    pub opening: Option<&'a Opening>,
    pub old_fields: &'a [String],
    pub count_entries: Option<&'a CountEntries>,
    pub lifecycle: &'a (dyn Fn(Object) + Send + Sync),
    pub stopping: Stop,
}

impl<'a> OpenRequest<'a> {
    pub fn new(
        kind: Arc<dyn Kind>,
        target: &'a Object,
        context: TargetContext,
        lookup: Lookup,
        ports: &'a UsedPorts,
        lifecycle: &'a (dyn Fn(Object) + Send + Sync),
        stopping: Stop,
    ) -> OpenRequest<'a>;
}

pub struct OpenedTarget(());

impl OpenedTarget {
    pub fn kind(&self) -> &Arc<dyn Kind>;
    pub fn target(&self) -> &Object;
    pub fn opened(&self) -> &Arc<Opened>;
    pub fn secrets(&self) -> &Env;
    pub fn warn(&self) -> Option<&str>;
    pub fn unused_secrets(&self) -> &[String];

    pub async fn close(self, env: &Env);
}

pub enum OpenResult {
    Open(Box<OpenedTarget>),
    Skipped {
        message: String,
        first_failed: bool,
    },
    Late,
}

pub async fn open_target(request: OpenRequest<'_>) -> OpenResult;

pub fn health_every(env: &Env) -> Duration;

// ksp_start::owner_ports
pub const OWNER_LABEL: &str = audit::PORT_KIND;

pub struct OwnerForward {
    pub name: String,
    pub description: String,
    pub local_port: Option<u16>,
    pub route: Object,
}

pub fn owner_forwards(inventory: &Inventory) -> Vec<OwnerForward>;

pub(crate) fn without_local_port(inventory: &Inventory, names: &[String]) -> Option<String>;

pub async fn port_busy(port: u16) -> bool;

pub type Taken = Arc<dyn Fn(u16, bool) -> Boxed<'static, Option<String>> + Send + Sync>;

pub type Entry = Arc<dyn Fn(Object) + Send + Sync>;

pub struct PortsSetup {
    pub masters: Arc<Routes>,
    pub lifecycle: Entry,
    pub record: Entry,
    pub changed: Arc<dyn Fn() + Send + Sync>,
    pub opening: Option<Opening>,
    pub stop: Stop,
    pub taken: Taken,
    pub gone: Option<String>,
}

pub struct OwnerPorts(());

impl OwnerPorts {
    pub fn new(forwards: Vec<OwnerForward>, setup: PortsSetup) -> OwnerPorts;

    pub async fn open_all(&self, stopped: &(dyn Fn() -> bool + Send + Sync));

    pub async fn check(&self);

    pub fn count(&self) -> usize;

    pub(crate) fn has(&self, name: &str) -> bool;

    pub(crate) fn list(&self) -> Vec<Value>;

    pub(crate) async fn reconnect(&self, name: &str, stop: Stop, again: Option<Again>) -> Vec<Message>;

    pub async fn close_all(&self);
}
```

**The end of `start`** is in one order (`cleanup` of src/start.js); a time is the most that a step is waited for. The stop first: the screen closes, then the stop signals of the opens fire, the page is told, the table closes, the terminal stops. Then: the control server (2 s); the health round (6 s); the call server (2 s); the reconnects (30 s, after which they write nothing more); the follower of the log; the review server (2 s); the owner ports; `close_forwards`; the targets, all at once, each with its tunnel; `close_all`; the private files; the askpass helper; and, when this run owned the folders, the session file, the CA bundle and the socket folder.

Inside `start` and for no other part: the health loop, the reconnects, the control server, the call server, the review server, the follower of the log, the session files, `rule_tester`, the page of `--view`, `startMany`'s line streams with the prefix of a project.

**The one reader of standard input.** It is read only while a `Chunks` or a `Keys` lives, else it takes the keys of an ssh or of a credential command that asks on the same terminal. `chunks()` is a `Chunks` that pulls one piece at a time from the `Input` (`Chunks::from_source` of `ksp-inventory`, which is being added), and what a reader leaves goes back to the `Input`. What is still unread is taken from the terminal at the end of a reader only: what is typed while none lives is the shell's, as with Node.

**The seams** that compile now are in `crates/start/tests/seams.rs` and `crates/screen/tests/seams.rs`.

### `ksp-screen`

`Screen` is owned by `ksp_commands` (`ksproxy start --interactive`), which hands it to `start` as `host.screen`, with `screen.rows()` and `screen.terminal()`, and gives `screen.say` to `ksp_ssh::route_master_stderr`. Drop and `close` give the terminal back.

```rust
// ksp_screen
pub struct ScreenOptions {
    pub io: Io,
    pub env: Env,
    pub input: Input,
    pub signals: ProcessSignals,
    pub label: String,
    pub several: bool,
    pub serves: String,
}

pub struct Screen(Arc<()>);

impl Screen {
    pub fn new(options: ScreenOptions) -> Screen;

    pub fn rows(&self) -> Rows;

    pub fn terminal(&self) -> Arc<dyn OwnerTerminal>;

    pub fn say(&self, line: &str);
}

impl ScreenHost for Screen;
```

### `ksp-commands` and the program

`ksproxy` calls one function. Its own helper for the tests of the part, with an `Io`, an `Input` and hooks, is the part's to add.

```rust
// ksp_commands
pub async fn run(args: Vec<String>, env: Env, kinds: Arc<Kinds>) -> i32;
```

`ksproxy` (`crates/ksproxy/src/main.rs`, written): `exec::at_start`, the panic hook, `take_part`; the page without a runtime (`run_page`), the askpass helper on a runtime of one thread, else `started::open_list` before a runtime of several threads, `ksp_commands::run`, `shutdown_timeout`.

### The order of work

Test first, as in wave 1: recorded answers, then the cases of the JavaScript tests in `CASES.md`. A test of Node that calls `main` of `cli.js` to reach `start` is a test of `ksp-start`: it calls `start` or `start_many` with a `Host`, an `Io` that keeps the text and an `Input::from_fd`. **"Root"** marks what needs the program file as a process of its own: it goes into `crates/ksproxy/tests/`, is written by the part, and passes only when all four are in. The other parts are `todo!()` until then: a test that would reach one waits too.

**web** — each step ends with a commit:

| Files, in this order | Tests of `test/` | Root |
| --- | --- | --- |
| `rules_history` (first: `start` and `screen` wait for it) | rules-history, rules-history-boundary | |
| `read`, `data`, `fields` | web-data, web-fields, warn-message; the `web/` parts of credentials, secret-texts, inventory-targets | |
| `tally`, `lines`, `project_lines`, `state` | web-state, web-state-parts, web-page-safety | where they run the page |
| `server`, `tester_route` | web-server, web-tester-route | |
| `page`, `lock`, `process` | web-page-process, web-process, build-binary (the page files) | web-process-real, web-page-run, the lock itself |

The other `web-page-*` tests test the JavaScript of the page and stay as they are.

**start** is written by two sessions, since it is the longest; no file is edited by both.

- `rust-start`: `lib.rs`, `io`, `signals`, `input`, `targets`, `routes`, `askpass`, `open`, `start`, `many`, `screen_host`.
- `rust-start-rows`: `live`, `table`, `owner_ports`, `rule_tester`, `reconnect` (the control socket and the order of a reconnect), `reconnect_cli`.

`rust-start`:

| Files, in this order | Tests of `test/` | Root |
| --- | --- | --- |
| `io`, `signals`, `input` | | |
| `targets`, `routes`, `askpass`, `open` (then `commands` can go on with `doctor`) | start-units, tunnel-open, tunnel-run-open, ssh-password, ssh-password-routes | |
| `start`: the opens, the session files, the log lines | start-inproc, start-inproc2, start-lines, start-said, start-sources, start-logs, start-no-connection, stale-order, cli-inproc (its start parts), tunnel-start, tunnel-run-start, ssh-password-start, ssh-password-tunnels, ssh-init-start, private-files-start, identity-file-start, credentials-start, call-start, broker-start, local-start, protect-start, review-start, refused-start, output-limit-start, rules-history-start, mcp-start, mcp-verbose-start, mcp-oauth-start, mcp-wide, the `*-kind`, `*-tunnel` and `sql-*` tests as far as they start a session, trust-start, kube-from-file, local-programs, kinds-echo, kind-live, refused-many, projects-hints, projects-secrets, projects-ports | e2e-processes, started, free-ports |
| `start`: `--view` | start-web, start-web-secrets | |
| `many` | start-many, start-many-order, kind-live-projects, projects-sessions | start-many and projects-sessions, where they start the program |

`rust-start-rows`:

| Files, in this order | Tests of `test/` | Root |
| --- | --- | --- |
| `live`, `table` (first: `rust-start` waits for them) | start-live, start-table, start-ids | |
| `owner_ports` | owner-ports, owner-ports-start, owner-ports-projects, portforward-flag, portforwards-start, portforward-cluster-start, portforward-texts | |
| `rule_tester` | rule-tester, start-rule-tester | |
| `reconnect`, `reconnect_cli` | reconnect-cli, reconnect-start, reconnect-login, reconnect-secrets, reconnect-projects, reconnect-review, reconnect-kinds, reconnect-tunnel, server-change-start | reconnect-cli (where it starts the program) |

A test of `rust-start-rows` that starts a session passes once `rust-start` is in.

**screen:**

| Files, in this order | Tests of `test/` | Root |
| --- | --- | --- |
| `places`, `keys`, `state` | start-screen-places, start-screen-keys, start-screen-state | |
| `view`, `term` (with the grid of `test/start-screen-grid.js`) | start-screen-view, start-screen-term | |
| `connect`, `boxes` (after `web`'s `fields`) | start-screen-connect, start-screen-boxes | |
| `lib` (the controller) | start-screen, start-screen-control, secret-texts (its screen part) | start-interactive-cli |

**commands** — `cli` first as far as it needs no other part:

| Files, in this order | Tests of `test/` | Root |
| --- | --- | --- |
| `cli`: the words, the usage (test/golden/usage.txt), `init`, `list`, `check`, `token`, `status`, `log`, `mcp`, `mcp-template` | cli, local-cli, refused-status, golden, list-command, log-format-cli, log-files, rules-cli, review-cli, token, listen-status, unknown-kind, unique-names-cli, jumps-cli, json-place-cli, mcp-template, examples-doc, agent-setup-doc, protect-cli, projects-cli, inventory-access-run | self |
| `secrets_cli`, `validate` | secrets-cli, secrets-from-file, validate | secrets-cli (where it starts the program) |
| `doctor` (after `targets` to `open` of `start`) | doctor, trust-doctor, trust-cli, identity-file-protect | doctor-leftovers |
| `portforward_cli` (after `owner_ports`) | portforward-cli, portforward-projects, portforward-start | |
| `expose_cli` | expose-command, listen-origin | expose-run, extra-ca-env-proxy |
| `cli`: `start` and `reconnect` | the usage and argument cases of start, start-no-listen | |

### The test files that stand in no table above

Every other file of `test/` is named by a `CASES.md` of wave 1, or here.

**Of wave 1, and named by no `CASES.md`:** the part named here reads each case, sees whether the crate already has its test, and writes what is missing.

| Test | Of | Read by |
| --- | --- | --- |
| hidden-forms | the hiding of a secret in an answer (`ksp-agent`, `ksp-http`, `ksp-data`) | `rust-start` |
| secret-wiring | header names and hidden forms of the http, data and mcp kinds (secrets' CASES.md gives it to them) | `rust-start` |
| review-hook-order | the order of the word checks before a review (`ksp-agent`; wire's CASES.md gives it to other parts) | `rust-start` |
| rules-at-kinds | `ruleAt` of every kind (base's CASES-rules.md names it in a list) | `rust-start-rows` |
| target-count | the count of the UP line (`ksp_base::traits::count_of`) | `rust-start` |
| local-exec | `cwd` and `minimal_env` of `ksp_base::exec` | `rust-start` |
| local | `ksp_base::local_folder` (its functions are in CASES-engines.md of base) | `commands` |
| projects-paths | `ksp_base::paths` | `commands` |

**Checked by the recorded answers:** local-audit, review-audit (the fields of a log line: `rust/answers/audit.jsonl.gz`, `log-format.jsonl.gz`).

**Stay JavaScript,** since they test no file of `src/` that is ported:

| Tests | What they test |
| --- | --- |
| guard, steady, mcp-server-tools-file | the harness and a stand-in server of the JavaScript tests themselves |
| e2e-host-values, e2e-stream-leaks | the driver of e2e/ |
| install-script, release-workflow | install.sh, the workflow and scripts/build-binary.mjs |
| site, docs-contents | the site and the documents |
| logic-docs | docs/LOGIC.md against `src/`, until that document names the Rust modules |
| web-page-commands, web-page-dom, web-page-dropdown, web-page-json, web-page-marks, web-page-pager, web-page-panels, web-page-pretty, web-page-rules, web-page-run, web-page-store, web-page-test-parts, web-page-test-popup, web-page-test-views, web-page-theme, web-page-views | the JavaScript of the page, which goes into the program unchanged |

Three of the page's tests compare it with the program, by importing `src/`. Once `src/` is gone each reads a file in `test/golden/` in place of the import, and a Rust test holds the crate to the same file:

| Test | Imports now | Reads then | Rust side |
| --- | --- | --- | --- |
| web-page-store | `claudeCommand`, `mcpConfig`, `projectUrl`, `nameOf` | agent-text.json: inputs and texts | `ksp_agent::agent_md`, `ksp_wire::listener_lines::project_url`, `ksp_start::targets::name_of` |
| web-page-views | `claudeCommand`, `mcpConfig`, `logFields` | agent-text.json, and log-fields.json: entries and cells | `ksp_agent::agent_md`, `ksp_base::audit::log_fields` |
| web-page-commands | the fields of `--log-format`, the kinds and their flags | program-words.json (usage.txt it reads already) | `ksp_wire::log_format::FIELDS`, `ksp_kinds::all` |

The files are written from the Node functions while they are there, by the session that removes `src/`.

## Between the two sessions of `start`

Inside the crate, so that the two never edit one file. `Rows`, `StartTable` and `OwnerPorts` have their `pub(crate)` functions above; the others:

```rust
// ksp_start::reconnect
pub(crate) struct Done {
    pub label: String,
    pub said: String,
    pub earlier: Vec<String>,
    pub open: bool,
}

pub(crate) trait Run: Send + Sync {
    fn ready(&self) -> Boxed<'_, bool>;

    fn port(&self, name: &str, send: Reply) -> Option<Boxed<'static, Vec<Message>>>;

    fn target(&self, name: &str, send: Reply) -> Result<Boxed<'static, Done>, String>;
}

pub(crate) fn reconnect(run: Arc<dyn Run>) -> Reconnect;

pub(crate) fn control_server(socket: &str, handle: Reconnect) -> Result<ControlServer, String>;

// ksp_start::rule_tester
pub(crate) enum Tested {
    Open(Object),
    NotOpen(String),
}

pub(crate) type TargetOf = Arc<dyn Fn(&str, &str) -> Option<Tested> + Send + Sync>;

pub(crate) struct TestRouter(Arc<()>);

impl TestRouter {
    pub(crate) fn new(send: Arc<dyn Fn(Value) + Send + Sync>) -> TestRouter;

    pub(crate) fn on_line(&self, line: &Object);

    pub(crate) fn register(&self, project: &str, kinds: Arc<Kinds>, env: Env, target_of: TargetOf) -> Registration;
}

pub(crate) struct Registration(());
```
