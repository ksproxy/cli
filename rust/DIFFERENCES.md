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

## A `ts` of the log that is not in ISO form

`Date.parse` of Node also reads older forms such as `Tue, 22 Dec 2026 10:00:00 GMT`. Rust reads the ISO forms, which are what ksproxy writes; a line with another form shows `--:--:--`. In listen.json such a time makes the whole file one of a wrong shape, so status shows no listener. The local time of a line is the one of the C library, so a machine whose time zone data differs from the data in Node can show another hour for an old date.

## A `file:` URL in a word of a command

The check of what a word reaches reads a `file:` URL without the package `url`: as it is written, and as a URL parser makes its path: tabs and newlines dropped, `\` taken as `/`, "." and ".." taken out. A host in the URL that Node refuses is skipped here, so its path is checked where Node checks only what is written. After a drive letter of Windows (`file:c:...`) the parser does more than Rust: it matters only for a state folder under `/c:`.

## The log after a write that stopped half way

A full disk or a kill in the middle of a write leaves a line without its end. Node writes the next line behind it, and both are lost to a reader. Rust starts the next line on a line of its own, so only the half one is lost.

## Time zones without their data, and a change of the clock

On a machine without time zone files a `TZ` such as `Europe/Paris` shows UTC in the times of a log line, Node the right hour. A `ts` without a zone in the hour before a change of the clock is read one hour off; ksproxy writes none.

## The words of a refusal of the http engine, after a slow rule

For a refused request, ksproxy also matches the rules with the request's body the other way, to say what keeps it out ("a JSON body is needed"). In Rust these passes start no new match once 400 ms have gone by since the decision began; the first refusal then stays. Node has no such limit. The request is refused in both. Example: 20 slow `regex(...)` rules before `POST /api +body`, and the request `POST /api` with no body.

## A tool of an MCP server with a very deep input schema

`mcp-tools.json` with 128 or more levels of objects and arrays gives the agent no direct tool at all; Node lists them. Example: one tool whose `inputSchema` holds `{"a":{"a":...}}` 200 levels deep. `mcp_call` reaches the tools as before.

## Half of a surrogate pair in a name that is cut

A target name over 64 UTF-16 units is cut for the answer and the log. When the cut falls between the two units of a character outside the basic plane, Node writes the half that is left as `\ud83d` in the JSON line, Rust writes U+FFFD. Example: the unknown server `"` + 40 times 😀 + `"` in a call of `ssh_exec`. The call is refused in both.

## A `decide` that throws

Where `decide` of a kind throws, as on a session file that was edited, Node gives the agent `internal error: ...` for a kind that is not brokered and writes no line in the log. Rust refuses the call, with a line in the log. This holds for every kind.

## A program that became another user, after its run

A run ends with `kill EPERM` when its program refuses a signal, as one that became another user does (`sudo`). Where another process of its group took the signal, the program has 1 s after a kill to end with its own code, and `kill EPERM` comes only then; Node waits for such a program without end, but for the output limit: there it signals again at the next output, and gives `kill EPERM` then if the group has no other member left. Rust then closes what it read from the program, so one that still writes ends at its next write (a broken pipe); Node keeps reading it while ksproxy runs. Example: `sudo tail -f log` ends with the next line of the log in Rust, and stays in Node.
## A request line that Node reads and Rust does not

Rust answers `-32700 Parse error` and carries out nothing, Node carries the message out:

- half of a surrogate pair, such as the command `"\ud800"` in a `tools/call`. The error carries the id of the request, so the client gets its answer. A notification and a response are passed over, as by Node.
- 128 or more levels of objects and arrays, and a number that no f64 holds, such as `"id":1e400`. The id of the error is null.

No entry goes to the log, where Node would log the refusal of such a call.

## A kind that panics

Where the JavaScript of a kind throws in `decide`, `ksproxy mcp` answers `internal error: ` and the message of the error. A kind of Rust that panics there gets `internal error: the call could not be decided`, with no text of the panic, which could hold a value; and the refusal is in the log, where Node writes no line. A panic of the scrub after the call ran answers `the output could not be shown`. Any other panic in `ksproxy mcp` answers `internal error: the call could not be carried out`, and one in `tools/list` `Internal error: the tool list could not be made`, each in place of Node's message. Inside `ksproxy start` the answers and the lines of the log are Node's.

## A program that became another user, after its run

## A remembered value with more levels than can be read again

An entry of the secret store whose value holds more than 126 levels of arrays and objects is not written: `the file is not an entry of the store`. Node writes it. Rust could write it too, but `js::parse` would then refuse it. No secret and no browser login has such a value.

## A key.json with numbers that scrypt of Node refuses

With r = 1 and N of 65536 or more in vault/key.json, the unlock fails in Node with an error of its scrypt after the passphrase was typed. Rust asks nothing and says `the store is locked: vault/key.json cannot be read`. ksproxy never writes such numbers, and the store opens in neither.

## A terminal that fails at a question

When the input fails in the middle of a hidden question, or raw mode cannot be set, Node ends the command with the error of the system. Rust takes the question as cancelled, and reads nothing without raw mode. Example: the terminal window is closed while the passphrase is asked.
## A few addresses of odd shapes

`js::url` reads an address as `new URL` of Node does, checked on millions made at random. Where they differ:

- `file:/%2e/C|/x`, where Node writes the drive `C:` and Rust keeps `C|`.
- `file:/a.b/%2e%2E/a:/..`: a drive that comes first only after `..` is left by the next `..` in Rust and kept by Node.
- Host names beyond ASCII are read as Node 26 reads them (the program files of the Node version are built with it). Node 24 differs both ways: it refuses `http://xn--0x7f.1ß/`, which Node 26 and Rust take, and takes `http://1.ل/`, which they refuse.
- A path that holds all of `x0--`, `x1--` to `x9--` is read by the package `url` alone: `a:/..` then keeps `a:`.

## The CA bundle of psql and mysql with `extraCaFiles`

Node writes into the bundle its own built-in CAs (Mozilla's), those of `NODE_EXTRA_CA_CERTS`, the system's and the extra ones. Rust has the built-in ones only as trust anchors, not as certificates (the package that holds them, `webpki-root-certs`, is not on the list), so its bundle holds `NODE_EXTRA_CA_CERTS`, the system's and the extra ones. Example: a server with a public certificate on a machine whose own store has no such root: psql trusts it through the bundle of Node, not through that of Rust. ksproxy's own TLS connections trust the built-in CAs in both.

A certificate that OpenSSL reads and that is no strict DER (a BER form) is refused by Rust with `holds a certificate that cannot be read`. The other way, some certificates with a changed byte are read by Rust and refused by OpenSSL (about 40 of 40,000 damaged files): such a file of `extraCaFiles` is taken here.
## TLS connections of the engines (http, redis)

The TLS library is rustls, with checks beside it for what Node asks and it does not. Rust refuses these, which Node takes:

- A certificate that names the host only in its common name (CN), and one of version 1.
- A part of a label as wildcard, such as `w*.example.com` for `web1.example.com`.
- An RSA key of fewer than 2048 bits.
- A certificate that says it is a CA and is shown as the server's own, under another CA.
- A CA with a secp256k1 key.
- TLS 1.2 with only CBC ciphers, RSA key exchange or DHE; key exchange with P-521, X448 or ffdhe only; a certificate with an RSA-PSS or Ed448 key, or signed with SHA-224 (rust/trials/lock/RESULT.md on the branch rust-lock).
- Six CAs that Node trusts are not in the built-in list: DigiCert Trusted Root G4, QuoVadis Root CA 1 G3 and 3 G3, Buypass Class 2 and Class 3, Certigna Root CA. `extraCaFiles` helps.
- `NODE_TLS_REJECT_UNAUTHORIZED=0` turns no check off, and `NODE_OPTIONS` such as `--tls-min-v1.0` change nothing.

The other way, Rust takes what one might expect it to refuse: a certificate signed with RSA-PSS (only a key of that kind is refused), and a root of version 1.

A server that offers only old ciphers gives a handshake failure with no code, where Node connects.

- Two CAs of one name, given or sent: Rust asks each what it may do and refuses at the first that may not sign, also when the chain goes through the other one.
- A name written in another type of string than in the CA (PrintableString, UTF8String) is found for a CA of `extraCaFiles` or the system, not for a middle certificate or a built-in root.
- A certificate with a critical `policyConstraints`, `inhibitAnyPolicy`, `nsCertType` or `ipAddrBlocks`: Node knows these, Rust refuses it.
- Rust takes, and Node refuses: a server sends two middle certificates of one name, the first of which leads to no root, and the other one does. Node follows the first only. The chain that Rust takes is whole and each CA on it may sign. 1 of 20,000 random chains.
- A middle certificate that the reader of ksproxy cannot read is not used, even where it would be a good one: one with a serial number of more than 20 bytes, which the standard forbids.
- Rust takes these and Node refuses them: an authority key id that names another key; two CAs of one name with the wrong one first; a given middle certificate whose own issuer only the server sends; a given root whose subject is its issuer but that another key signed.

## The head of a reply, and proxies (send)

- A server that sends more than 100 early replies (1xx) before its reply, or more than 64 KiB of them, gets `the service could not be reached`; Node waits until the time is over.
- A header whose name is digits only (`"42": "a"`) goes out before `host` in Node, and in its place in Rust.
- A reply of HTTP/1.0 with `transfer-encoding: chunked` or `gzip`: Node reads its body, Rust refuses the reply.
- Rust also takes a reply with the same content length twice or as `2, 2`, with a length beside chunks, with a bare LF as line end, with `2 ` as the size of a chunk, or with a 103 that says `connection: close`; Node refuses them. Rust refuses HTTP/2.0 and 0.9 in the status line, which Node takes.
- Node counts the blanks behind a header value in its limit of 16 KiB; Rust does not see them.
- A proxy address that Node cannot read makes Node fail at its start; in Rust each request that would use it fails.
- The proxy variables are read by Rust as Node 26 reads them when the first request is sent.
- The answer of a proxy to CONNECT: Node drops bytes that came with its head behind the empty line, Rust fails on them; `HTTP/2`, `HTTP/2.0`, `http/1.1`, `HTTP/1.2` and `ICY` with 200 open a tunnel in one and not in the other; a proxy that closes after its 200 gives another reason in the doctor check.

## br and zstd replies (send)

- Some damaged zstd replies are read in Rust where Node says `the reply was cut off`: the library checks the content size and the check sum, not all of what libzstd checks inside a block. 121 of 20,000 random bodies with a flipped bit or other damage, all of them of the flipped kind.
- A reply that does not decode can show more or less of the text before the damage than Node shows.
- A zstd reply that stops inside a frame is `the reply was cut off`, as for Node 24 and 26.
- A zstd frame holds its text back until it is past the window of the frame (at most 128 MB, as Node). Past the output limit ksproxy stops at once, where the blocks say their size or are whole blocks of 128 KiB; a reply of small compressed blocks waits until the frame ends or the time is over, and its memory can reach the window.

## A call that nobody ran, in the log

`ksproxy mcp` sends GO only after the session acknowledged its call, and without GO the session runs nothing. When the acknowledgement is cut (the session ends in the middle of the line), or the write of GO fails, Node answers the agent and nobody writes the call in the log. Rust gives the agent the same text and writes the call in the log as not sent. Example: the session sends `{"received"` and ends.

A wait of less than 1 ms counts as over: the call is not sent. Node would ask with a wait of 0, which a session takes for a call that needs no GO. ksproxy itself never waits so short.

## The close of the call socket at a stop

At a stop, the close of the call socket waits for the calls that it stopped to end, 1 s at most, so that their end is in the log before `start` counts them; Node needs no wait. Example: a call whose reviewer does not answer when the session stops: the stop takes 1 s longer.

## A client that ends its side with its request

A client of the call socket or the control socket that ends its own side right after its request, without waiting, gets what the handler answers without any wait from Node (a refusal, as a rule), and in Rust nothing. Both give it nothing when the call takes longer. ksproxy itself never does so. Example: `printf '...\n' | nc -N -U call-sock`. A client that sends a whole request and closes at once has its call run by Rust, and by Node not always.

## The network listener

- The requests of one connection are handled one after the other, and nothing is read after an answer that closes. Example: of two requests that are sent at once, the second is read once the first has its answer. The clients of MCP send one request and wait.
- A client that ends its side together with its request can get an answer from Node where Rust closes without one, as on the call socket.
- After a request with `Connection: upgrade` and `Upgrade`, Rust reads the bytes behind it as the next request.
- After the answer 417 (another `Expect` than `100-continue`), a broken body gets 400 in Rust, where Node may close without it.
- A line of a head that is both too long and broken gets 431 in Rust, 400 from Node.
- A first line with `RTSP/1.0` or `ICE/1.0` gets 400 in Rust, 405 from Node.
- A certificate or a key that rustls does not take makes no server: an RSA key under 2048 bits, an Ed448 key, a certificate that is no X.509 v3. The text is that of Node for one that cannot be read. A client without TLS 1.2, ECDHE and an AEAD cipher cannot connect.
## fetch (the MCP transport, the logins, the reviewer)

Rust follows `fetch` of Node 24.24 (undici 7), and of Node 26 where the two differ: a plain request goes to a proxy whole, not through a tunnel.

- A proxy login with a password and no user name is sent by Rust; no Node sends it.
- Node adds `content-type: text/plain` to a text body that has no type; Rust sends the body without one.
- An `https://` proxy that is an address works in Rust.
- NO_PROXY keeps from the proxy what Node 24 keeps and what Node 26 keeps beside it.
- Events of a zstd stream are held until the window of the frame is full or the stream ends; `fetch` never asks for zstd.
- A body without a length that ends in a reset: Node takes it as whole, Rust as broken off.
- A damaged size of a chunk gives a reason in Rust where Node gives none; blanks at the end of a header value are dropped; a `connection` header of another word than close or keep-alive can be taken or refused differently; `sec-fetch-mode` of the caller, and `proxy-connection: keep-alive` in CONNECT, follow Node 24.

- A `socks5://` proxy: Node speaks SOCKS5 with it; Rust does not, and the request fails.

- One connection for each request, closed after it; Node keeps a connection open for the next one. The header says `connection: keep-alive` as Node's does.
- A proxy address that Node cannot read, or of another scheme than http and https, makes Node fail at its start; in Rust each request that would use it fails.
- More than 100 early replies (1xx) before the reply, or more than 64 KiB of them, are a failure; Node waits.
- A piece of a compressed body that unpacks to more than 128 MB is a failure.

- A zstd frame holds its text back until it is past the window of the frame (at most 128 MB, as Node), so the memory of one reply can reach that.

## A SOCKS proxy

On purpose, and no difference for `send`: with a `socks://` proxy variable the `http` engines go direct, as `http` of Node does. `fetch` refuses such a request and says why, where Node speaks SOCKS with the proxy.

