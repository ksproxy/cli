# The interfaces between the parts

What a session that writes one part needs. It may change only its own crate and add lines to `DIFFERENCES.md`; a change here, in `ksp-base`, in a `Cargo.toml` or a package it needs, it asks of the main session.

**Contents:** [Rules for a part](#rules-for-a-part) · [Where the shared functions go](#where-the-shared-functions-go) · [Not there yet](#not-there-yet) · [ksp-base](#ksp-base)

## Rules for a part

**The Node version is right.** Test first: the recorded answers (`answers::check`), then each case of the JavaScript tests, in `CASES.md`. `answers` is behind a feature that the dev-dependencies of each crate switch on.

**JSON, text, numbers** (`clippy.toml` refuses the Rust forms):

- Read JSON with `js::parse` only; write it with `js::stringify` or `js::stringify_pretty`. Never write a `Value` with `{}` or `to_string()`, and never `text.parse::<Value>()`: clippy does not see these two.
- White space and case: `js::trim`, `js::split_space`, `js::lower`, `js::upper`. Length and pieces count UTF-16 units: `js::len`, `js::slice`, `js::Units`. Order of `sort()`: `js::compare_units`.
- Paths: `js::path`, not `std::path`. Error texts of the system: `js::system_error`.
- A value built in Rust from data goes through `shared::too_deep` before `js::stringify`.

**Processes and the terminal:**

- Run a program with `exec::run`. Where a part must spawn by itself: build it with `exec::command` (the whole environment, nothing inherited), take `started::starting()` before the spawn and give it the program (`Starting::noted`); `None` means ksproxy is ending, so start nothing. While a `Starting` is held, await nothing, and call neither `started::exit` nor `started::end_listed` on the same thread: it would wait for itself. A program that runs on its own gets a session of its own (`setsid`), never only a group.
- `exec::run_sync`, `exec::programs_below` and `exec::end_programs` block: from async code call them in `tokio::task::spawn_blocking`.
- Raw mode is set with `started::RawMode` only.
- A part that listens for SIGINT, SIGTERM or SIGHUP holds a `started::Claim` while it does.
- Leave the program by returning from `main` or through `started::exit`; `std::process::exit` is refused. The program calls `started::open_list` first of all, before it makes its runtime. No profile sets `panic = "abort"`.
- Signal with `session::signal` (one program) or `session::signal_group`.

**Secrets:** a type that holds a secret (a password, a token, an environment with credentials, a connection string, the output of a credential command) has no derived `Debug`: write it by hand with `***` or lengths, with a test. `Env` and `exec::Ran` do.

**Code:** no `unwrap`, `expect` or indexing on data from outside; `unsafe` only where libc needs it, each block with one line on why it is right; comments say why, in short plain sentences. No safety rule that Node does not have.

**Before each push:**

- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test`.
- `cargo check --workspace --all-targets --target aarch64-apple-darwin` (`rustup target add aarch64-apple-darwin`; no Mac is needed).
- Author and committer are those of the last commit of `origin/main`, for merges too (`git config user.name` and `user.email` from `git log -1 origin/main`). No attribution line, no real host, login or name.
- After a push, send the main session the commit and end the turn, so that its messages are seen.

## Where the shared functions go

Crates cannot import each other in a circle. In `src/`, `start` and `commands` do, and `web` reaches into `commands`. Three files go elsewhere than the table of the plan says, and then the order is `web` < `start` < `screen` < `commands` (each may use those before it, and all of wave 1).

| Circle | Made by | Where it goes |
| --- | --- | --- |
| start ↔ commands | `start.js`, `start-many.js` use `owner-ports.js` (`ownerForwards`, `ownerPorts`, `sharedWarning`, `withoutLocalPort`, `OWNER_LABEL`); `commands` uses `start` | the whole file into `ksp-start` |
| start ↔ commands | `start.js`, `start-many.js` use `rule-tester.js` (`answerTest`, `makeTestRouter`) | the whole file into `ksp-start` |
| start ↔ commands, web → commands | `start.js` (`recordRules`, `ruleLookup`), `web/state.js` (`ruleLookup`, `ruleTextAt`) and `rule-tester.js` (`rulesAt`) use `rules-history.js` | the whole file into `ksp-web` |

One way only, and they stay: `commands` → `start` (`cli.js`, `doctor.js`, `portforward-cli.js`, `validate.js`: `start`, `startMany`, `loadProject`, `openTarget`, `makeStartTable` and the like), `commands` → `screen` (`makeScreen`), `screen` → `start` (`makeRows`), `screen` → `web` (`fieldsOf`, `rulesOf`), `start` → `web` (`openPage`). `entry.js` and `kinds/index.js` are the program crate `ksproxy`; the list of kinds is handed to every part as an argument.

## Not there yet

- Waiting for the rules (`allowlist`, `block`): the `Kind` trait and its types, `SshConnections`, `SecretFiles`, `SessionLink`, the stand-ins, `checks` of rules (`checkAllow`, `checkBlock`, `checkCommon`, `checkReview`), `sshConnection`, `checkSshOptions`, `checkTunnel`, `kubeConnection`, `audit`.
- Waiting for the branch of the engines: `resolveProgram`.
- Waiting for a package: `rules_id::rules_id` (sha256), `trust` (reading a certificate).
- Not ported: `credentialRefs`.

So a kind cannot be written from this page yet.

## ksp-base

In code, `ksp_base::`; the fields of each type are explained where it is declared. Also `Env` (the variables as a map, and the state folder of a run in a field of its own) and `Object` (a JSON object that keeps the order of its keys).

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
- `const SSH_CONNECTION_KEYS: [&str; 6]`: The fields of the connection to a server: an ssh target has them, and so has a new server of a port forward.
- `const KUBE_CONNECTION_KEYS: [&str; 3]`: The fields of the connection to a cluster, the same way.
- `const CLUSTER_HOST: &str`: The host of the route through a cluster: no ssh host has a ":", so none is ever taken for one.
- `const LOADER_PREFIXES: [&str; 2]`: The starts of the variables that a program's loader reads.
- `const DEFAULT_OUTPUT_KIB: u64`: The output limit of a target, in KiB per stream: the default, and the most `maxOutputKiB` may set.
- `const MAX_OUTPUT_KIB: u64`: The most `maxOutputKiB` may set.
- `const END_PART_KIB: u64`: The end of a stream that a cut answer also shows when the whole stream was read, in KiB.
- `fn is_host(value: &str) -> bool`: A host: `^[A-Za-z0-9][A-Za-z0-9._@-]*$`.
- `fn is_target_name(value: &str) -> bool`: The name of a target: `^[a-z0-9][a-z0-9-]{0,30}$`.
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
- `fn after_it_got_text(code: i32, name: &str) -> String`: For openMaster: ssh failed after this login gave it the value.
- `fn end_text(error: Option<&str>, given: bool, name: &str, code: i32) -> String`: The text of a login whose ssh exited with `code`: the login's own error first, then the value it gave, then the code.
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

### `store_file`

`readFileOfStore` of src/vault.js: how ksproxy reads a file of the secret store, which other parts read too.

- `const MAX_STORE_FILE_BYTES: usize`: The most bytes of a file of the store.
- `const UNREADABLE: &str`: The texts of the `VaultError` of a file that cannot be used.
- `const NOT_REGULAR: &str`: The store file is no regular file.
- `const TOO_LARGE: &str`: The store file is over the limit.
- `fn read_file_of_store(file: &str) -> Result<Option<Vec<u8>>, &'static str>`: The bytes of a file of the store, or None when it is not there.

### `traits`

The interfaces between the parts (rust/INTERFACES.md).

- `type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>`: The future of a trait function, which `dyn` can hold.
- `trait Duplex: AsyncRead + AsyncWrite + Send + Unpin`: A stream both ways: a socket, or a stream over a shared ssh connection.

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
