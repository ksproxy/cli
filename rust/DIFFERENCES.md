# Where the Rust program differs from the Node version

One entry for each difference that cannot be removed, with an example. The owner decides.

## Half of a surrogate pair

JavaScript text can hold half of a pair (`"\ud800"`); Rust text cannot, and `serde_json` refuses the whole line.

- Input that holds one is refused as not valid. Example: the request `{"command":"echo \ud800"}` is not valid JSON for ksproxy. So is a half that a second equal key replaces: `{"a":"\ud800","a":1}`, where Node keeps only the second value.
- Where ksproxy itself cuts a pair in two, the half is U+FFFD, which Node also writes to a file or a terminal. Example: `clip("a😀b", 3)` is `a�…`.

## A server name that is not ASCII, after a reconnect

`ksproxy start` keeps the server of a `uriEnv` target to say when a reconnect uses another one. Node writes a host that is not ASCII in its punycode form first; Rust only lower-cases it (no package for it). So the line `now connects to another server` can appear where Node gives none, when a string changes between the two spellings of one server. Example: `ÄB.example` and `xn--b-zfa.example`. The same holds for a host that holds `/ ? # @ \`, which no database address does.

## A local target without a folder

A target whose `cwd` is missing or empty is refused, by the folder rule (`folder cannot be resolved`) and for each word. Node refuses a missing `cwd` too, but judges the folder that ksproxy runs in for an empty one. The inventory never gives such a target.

## The words for a program that cannot be run with such an argument

An argument or a path that holds the byte 0 cannot be handed to a program. Node and Rust both refuse it and report that the program did not start, with other words. Example: Node `The argument 'args[1]' must be a string without null bytes. Received ...` (which repeats the argument), Rust `spawn /bin/echo nul byte found in provided data`.

## JSON that Node reads and `js::parse` refuses

- A number that no f64 holds. Example: `{"n":1e400}` is `Infinity` to Node; ksproxy in Rust says the text is not valid JSON. So is such a number that a second equal key replaces: a request with `{"a":1e400,"a":1}` in its body is refused, where Node takes it and keeps only the 1.
- 128 levels of arrays and objects, or more. Node reads far deeper and then refuses a call of more than 64 levels as too deep; a call of 128 levels or more is refused here as not valid JSON. The limit keeps any input from running ksproxy out of stack.
- So an inventory file that holds 128 levels, or such a number, is refused as `inventory FILE is not valid JSON`, with no line and column. Node reads it and then accepts the file, or refuses it with another text. Example: an entry with a field nested 200 deep, where Node says `unknown key "x"`.
- The same file of another project counts as one that cannot be read: no local target opens and no port of a kind or port forward, until it is put right. A file that holds half a surrogate pair does so too, which Node accepts; its credential variables are still kept from a credential command. Where such a file, this project's too, holds 128 levels or such a number, ksproxy cannot name its credential variables and says so instead of running a credential command. A `session.json` of another project with 128 levels or such a number counts as a file that cannot be read for the ports. Example: `"description": "\ud800"` in `projects/ops.json`.

## The marks of Unicode

`js::is_nonspacing_mark` and `js::is_enclosing_mark` (`\p{Mn}`, `\p{Me}`) and the case of letters were tabled with Node 24.24. A newer Node can know a character that they do not.

## A damaged or strange compressed reply

- A gzip reply whose later member has another method than deflate, or that is one wrong byte alone: Rust says `the reply was cut off`, Node gives the text. Example: the single byte `x` under `content-encoding: gzip`.
- The work of one reply is limited: all layers of its encodings together may make 64 times the output limit and 1 MB, and each member of a gzip reply counts as 256 bytes beside what it gives. Past that it is `the reply was cut off`. Node has no such limit and can work for seconds on a few thousand bytes that give no text.
## A home folder that is set but empty

With `HOME=` (set, empty) Node takes it, so that `~/.ksproxy` is a folder under the working one. Rust takes the home folder of the user's entry in the system instead.

## `regex(...)` rules

The engine is a copy of `regress` that answers as `RegExp` of Node 26 (rust/vendor/regress/KSPROXY.md).

- **Groups at most 250 deep.** A rule with more is refused when the inventory is read: `regex does not compile: Invalid regular expression: /.../: more than 250 groups inside each other`. Node takes thousands. Two rules of the recorded tests are deeper; both are made by a test.
- **More than 65,535 repeats in one rule** are refused in the same way. Node takes such a rule, and then it never matches.
- **A rule too big for the engine of Node** is taken there, and then every match fails at once: such an allow rule matches nothing, and such a block rule stops every call. Rust runs the rule as it is written. Example: `regex(rm ` + 4,500 times `.{3}` + `|b)`. Node's edge is at about 16,600 characters of `.{3}`, or 32,800 of plain text.
- **A match may take 400 ms,** in Node 100 ms. The texts `took longer than 400 ms` say so. A rule that is too slow matches nothing in an allow list and blocks in a block list. So the two decide otherwise in both directions:
  - A match that is too slow in Node and not here gets the answer that the rule really gives. So a block rule can let a call through here that Node stops, and an allow rule can allow one that Node refuses. Example: block `regex((?:\S+ ?)+ zz)` on `get pods -n web --all secrets abc -x`, which it does not match.
  - A match that is too slow here and not in Node is refused or blocked here.
  - Counted on 39 million pairs of a pattern and a text: 27 too slow in Rust only, 257 in Node only. 25 of the 27 are random patterns; the other 2 take Node over 100 ms too when nothing else runs. Example: `(?:(^(?:|\1)){7}){7}` on `bb`.
- **A pattern with 1,000 or more groups or spaces in a row that may be left out** names no word beside them. Node follows them further, so it can name one there and allow what Rust refuses. Example: 1,100 times `(?:a )?` and then `--force`.
- **A name written twice** as in `(?<a>(?<a>x)|y)`: Node 26 and Rust refuse the rule, Node 24 takes it.
- **A group with the flag `i`,** such as `(?i:drop)`, is taken. 0.25.1 and later refuse it on Node.js 24 and 25, whose engine can miss what it matches, and take it on Node.js 26. The engine here misses none: 0 wrong answers against Node.js 26 in 12 million pairs with single characters, classes and escapes, half of them in such a group, and in 1.6 million pairs with random patterns; and each UTF-16 unit against each other one. So `caseGroupProblem` and `withCaseGroups` are not ported, and the 40 recorded answers of `caseGroupProblem` are not checked.

## An address that Node cannot read, in the check for secrets

A value such as `postgres://user:pass@db1/x` looks like a secret because it has a user part. Node asks `new URL` whether it is an address at all; until the package `url` is here, Rust checks only the port and the host. So a text that `new URL` refuses for another reason counts as a secret in Rust and not in Node when it has a user part, or a query name that looks like a secret (`https://we%b1/?api_key=1`): a plain header with such a value is refused, or a description gets a warning.

## A refusal that points past the last word, in the rule tester

While the rule tester marks, Node throws where a refusal of a SQL target stands on a word that the statement does not have. Rust refuses with the reason and without that mark. Example: the postgres statement `copy t to`, and the sqlite statement `.`. Both refuse the call.

## A `ts` of the log that is not in ISO form

`Date.parse` of Node also reads older forms such as `Tue, 22 Dec 2026 10:00:00 GMT`. Rust reads the ISO forms, which are what ksproxy writes; a line with another form shows `--:--:--`. The local time of a line is the one of the C library, so a machine whose time zone data differs from the data in Node can show another hour for an old date.

## A `file:` URL in a word of a command

The check of what a word reaches reads a `file:` URL without the package `url`: as it is written, and as a URL parser makes its path: tabs and newlines dropped, `\` taken as `/`, "." and ".." taken out. A host in the URL that Node refuses is skipped here, so its path is checked where Node checks only what is written. After a drive letter of Windows (`file:c:...`) the parser does more than Rust: it matters only for a state folder under `/c:`.

## The kind `local` and a broken session

- A local target of the session with no `cwd`, an empty one or one that is no text allows no call, also none without an argument: `this target's folder is not acceptable`. Node takes the folder that it runs in for an empty one. Example: allow `uptime`, `cwd` left out. `ksproxy start` never writes such a target.
- Where Node fails with an error of its own, the call is refused with that text. Example: a block rule that is a number (`a block rule must be a string`).
- An allowed call on a target with no `cwd`, an empty one or one that is no text starts nothing: `no folder to run in`. Node starts the program in the folder that ksproxy runs in.
## The kind `ssh` and a broken session

`ksproxy start` never writes such a target; only an edited session file holds one.

- A list of rules that is a text and not `"any"` allows nothing: `allow must be "any" or an array of rule strings`. Node takes each character of the text for a rule. Example: `"allow": "w"` allows the command `w` in Node.
- A target whose name is no text starts nothing: `a target without a name`. Node hands the name to the start of the program, which fails.
- Where Node fails with an error of its own, the call is refused with a text. Example: a block rule that is a number (`a block rule must be a string`), or a rule of `allow` that is a number, when no rule before it allows the call.

## The log after a write that stopped half way

A full disk or a kill in the middle of a write leaves a line without its end. Node writes the next line behind it, and both are lost to a reader. Rust starts the next line on a line of its own, so only the half one is lost.

## Time zones without their data, and a change of the clock

On a machine without time zone files a `TZ` such as `Europe/Paris` shows UTC in the times of a log line, Node the right hour. A `ts` without a zone in the hour before a change of the clock is read one hour off; ksproxy writes none.
A value such as `postgres://user:pass@db1/x` looks like a secret because it has a user part. Node asks `new URL` whether it is an address at all; until the package `url` is here, Rust checks only the port and the host. So a text with a user part that `new URL` refuses for another reason counts as a secret in Rust and not in Node: a plain header with such a value is refused, or a description gets a warning.

## The words of a refusal of the http engine, after a slow rule

For a refused request, ksproxy also matches the rules with the request's body the other way, to say what keeps it out ("a JSON body is needed"). In Rust these passes start no new match once 400 ms have gone by since the decision began; the first refusal then stays. Node has no such limit. The request is refused in both. Example: 20 slow `regex(...)` rules before `POST /api +body`, and the request `POST /api` with no body.

## A redis target of a session file that was edited

A target that no inventory gives is refused here where Node goes on with what it holds:

- `allow` that is not `"any"` and not a list of texts: every call is refused. Node walks what is there. Example: `"allow": ["GET *", 5]` lets Node run `GET k`; `"allow": "G"` is read letter by letter.
- A `host` that is no text, a `port` or `db` that is no whole number in range: nothing is sent. Node can send a command all the same, such as `SELECT null` for `"db": null`.
- A `host` that is the empty text: Node connects to this machine, Rust says the server could not be reached.
- What is only listed or written differs too: the record of a target with `"block": {"length": 1}` holds no `block`; a missing `userEnv` or `passwordEnv` names no variable where Node lists `null`; and the tunnel address of `"host": ["a"]` is an error where Node gives `a:6379`.
## A tool of an MCP server with a very deep input schema

`mcp-tools.json` with 128 or more levels of objects and arrays gives the agent no direct tool at all; Node lists them. Example: one tool whose `inputSchema` holds `{"a":{"a":...}}` 200 levels deep. `mcp_call` reaches the tools as before.

## Half of a surrogate pair in a name that is cut

A target name over 64 UTF-16 units is cut for the answer and the log. When the cut falls between the two units of a character outside the basic plane, Node writes the half that is left as `\ud83d` in the JSON line, Rust writes U+FFFD. Example: the unknown server `"` + 40 times 😀 + `"` in a call of `ssh_exec`. The call is refused in both.

## rulesVersion in the log

Until the SHA-256 package is there, a `call` and `call_start` entry has no `rulesVersion`. `ruleAt` is there. Nothing decides from either.
## A `decide` that throws

Where `decide` of a kind throws, as on a session file that was edited, Node gives the agent `internal error: ...` for a kind that is not brokered and writes no line in the log. Rust refuses the call, with a line in the log. This holds for every kind.

## A command target of a session file that was edited

As for redis, a target that no inventory gives is refused here where Node goes on with what it holds: an `allow` that is not `"any"` and not a list of texts, or a `block` with a rule that is no text, refuses every call. Example: `"allow": ["list ...", 5]` lets Node run `list a`.

A `file:` URL with a host that Node cannot read, such as `file://call%2Fid`, is checked here as a path (above), so a word of a command target with such a URL can be refused where Node passes it on.

## A kafka target of a session file that was edited

As for redis and command: an `allow` or a `block` that is not a list of texts refuses every call, where Node goes on with what it holds, and a `bootstrap` that is no text starts no client. Half a surrogate pair that an escape of a client file makes is U+FFFD in what is hidden.

## A program that leaves a locked folder in its working folder

A program of a command or kafka call can leave a folder in its working folder that its owner may not read (`mkdir x; chmod 000 x; touch`). Node then fails to remove the working folder and answers with an error in place of the result (as a user other than root). Rust takes the folder back, removes it and gives the result.

## A mongodb target of a session file that was edited, or a call without its secret

As for the other kinds: an `allow` or a `block` that is not a list of texts refuses every call, where Node goes on with what it holds. Where the variable of the connection string is not there, Node fails with `Cannot read properties of undefined`; Rust gives the text of a string that is no connection string.
## A SQL target of a session file with a rule that is no text

`decide` of postgres and mysql refuses every call when `allow` or `block` of the target is not a list of texts. Node goes on where it does not reach that entry. Example: `"allow": ["select ...", 5]` in a session file that was edited by hand: Node allows `select 1`, Rust refuses it. The inventory never gives such a target.
## A request line that Node reads and Rust does not

Rust answers `-32700 Parse error` and carries out nothing, Node carries the message out:

- half of a surrogate pair, such as the command `"\ud800"` in a `tools/call`. The error carries the id of the request, so the client gets its answer. A notification and a response are passed over, as by Node.
- 128 or more levels of objects and arrays, and a number that no f64 holds, such as `"id":1e400`. The id of the error is null.

No entry goes to the log, where Node would log the refusal of such a call.

## A long tool name of an MCP server, with `--all-projects`

Until the SHA-256 package is there, a tool whose name `PROJECT__TARGET__TOOL` is over 50 characters, or whose project's name holds `__`, is not listed and cannot be called; `list_targets` leaves its name out. Node gives it a shortened name. `mcp_call` with the target's full name reaches the tool.

## A kind that panics

Where the JavaScript of a kind throws in `decide`, `ksproxy mcp` answers `internal error: ` and the message of the error. A kind of Rust that panics there gets `internal error: the call could not be decided`, with no text of the panic, which could hold a value; and the refusal is in the log, where Node writes no line. A panic of the scrub after the call ran answers `the output could not be shown`. Any other panic in `ksproxy mcp` answers `internal error: the call could not be carried out`, and one in `tools/list` `Internal error: the tool list could not be made`, each in place of Node's message. Inside `ksproxy start` the answers and the lines of the log are Node's.
## A program that became another user, after its run

A run ends with `kill EPERM` when its program refuses a signal, as one that became another user does (`sudo`). Where another process of its group took the signal, the program has 1 s after a kill to end with its own code, and `kill EPERM` comes only then; Node waits for such a program without end, but for the output limit: there it signals again at the next output, and gives `kill EPERM` then if the group has no other member left. Rust then closes what it read from the program, so one that still writes ends at its next write (a broken pipe); Node keeps reading it while ksproxy runs. Example: `sudo tail -f log` ends with the next line of the log in Rust, and stays in Node.
