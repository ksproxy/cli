# Where the Rust program differs from the Node version

For users of ksproxy: each entry says what the Node version does and what the Rust program does, with an example. These differences are the ones that are not removed. The owner decides.

**Contents**

- [What you may notice](#what-you-may-notice): [rules](#rules), [start and the screen](#start-and-the-screen), [the web page](#the-web-page), [the commands](#the-commands), [http and TLS](#http-and-tls), [SQL clients](#sql-clients), [MCP and logins](#mcp-and-logins)
- [Rare](#rare): [rules](#rules-1), [files and inventory](#files-and-inventory), [start and the screen](#start-and-the-screen-1), [the web page](#the-web-page-1), [the commands](#the-commands-1), [http and TLS](#http-and-tls-1), [MCP and logins](#mcp-and-logins-1), [kubernetes](#kubernetes)
- [Only after an edit of ksproxy's own files, or in a broken session](#only-after-an-edit-of-ksproxys-own-files-or-in-a-broken-session)

## What you may notice

### Rules

- **A slow `regex(...)` rule.** A match may take 100 ms in Node and 400 ms here, and the text says which. A rule that takes longer matches nothing in an allow list and blocks in a block list. So near that limit the two can decide differently, in both directions: what is too slow for Node only gets its real answer here (a block rule can let through what Node stops, an allow rule can allow what Node refuses), and what is too slow only here is refused here. Example: the block rule `regex((?:\S+ ?)+ zz)` on `get pods -n web --all secrets abc -x`, which it does not match.

### Start and the screen

- **A fault of the program itself.** Where Node ends on an error that nothing caught, it prints the message of the error. The Rust program prints `ksproxy: internal error` and never the message, which can hold a value, and ends with 1. `doctor`, `portforward` and `expose` first close what they hold, as Node does, and their line says `error: internal error`. A call of `ksproxy mcp` that meets such a fault is answered `internal error: ...` without the message, and a check of `doctor` says `the check failed` in both. In `expose`, a fault while it takes one connection only cuts that connection. Example: a fault during `doctor` gives `-- doctor FAIL stopped: error: internal error`.
- **A stop before several projects begin.** While `start` of several projects opens the page of `--view` or shows the picker, a stop signal ends the Node process by the signal. The Rust program ends with the exit code that a shell shows for that (130, 143, 129). Example: `kill -INT` at the picker: a program that waits sees "exit 130" where Node gives "killed by SIGINT".
- **A call that waits for its review at a stop.** Both write it to the log. Rust also shows its row (`DENIED`, `review stopped`) and counts it. Example: Ctrl-C while a reviewer has not answered: Node `0 calls: 0 ok, 0 failed, 0 denied`, Rust `1 calls: 0 ok, 0 failed, 1 denied`.

### The web page

- **The page process is locked.** Before it answers the browser it limits itself: it reads only the files and folders that the page shows, writes nothing, starts no program and makes no network connection. Node does not limit itself. It can still connect to unix sockets (files and, before Linux 6.12, abstract ones) of your user: before Linux 7.1 to any of them, from 7.1 on to those in the folders `s` and `p` of ksproxy, `call-sock` beside `ctl-sock` among them; Node does not limit that either. `stat`, `readlink` and an open that only names a file still work on every path, but not the contents of another file. What you see of it:
  - On Linux without Landlock (before 5.13, or switched off) there is no page: `start` says `the page process ended` and works as usual. Node shows the page.
  - On Linux an `inventory.json` that an editor replaces by renaming is no longer read by the page until the next `start`.
  - On Linux a folder of the page that does not exist is made (mode 700) when the page starts: the state folder, those above it, and `projects`, `session`, `logs`, `p`, `listen` and `s`.
  - A link that leads out of the folders of the page is not followed. Example: `projects` as a link to another folder works; a file in it that is a link elsewhere shows as not there.
- **Full paths of the agent setup.** The view "Full paths" of Node names the program that runs it and its script (one program only for the Node program file). Here it names one program and no script.

### The commands

- **`mcp-template json`.** Node, run from a package or the source, writes `"command": ".../node"` with `"args": ["--disable-sigusr1", ".../ksproxy.js", "mcp"]`. The Rust program writes `"command": ".../ksproxy"` with `"args": ["mcp"]`. A configuration that was made for one does not start the other.
- **An output that nobody reads any more.** `ksproxy list | head -1`: Node prints `Error: write EPIPE` with its stack and ends with 1. Rust says nothing and ends with the code of the command.
- **An output that cannot be written.** `ksproxy log > /dev/full`: Node ends with the trace of the error. Rust says `ksproxy: ENOSPC: no space left on device, write` and ends with 1.
- **A SIGINT signal (`kill -INT`, not the Ctrl-C key) at a question of `secrets` or in the picker of `portforward`** ends the Node process by the signal. Rust gives the terminal back and exits with 130.

### http and TLS

- **Certificates and servers that are refused here and taken by Node:**
  - a certificate that names the host only in its common name (CN), or one of version 1
  - a part of a label as wildcard, such as `w*.example.com` for `web1.example.com`
  - an RSA key of fewer than 2048 bits
  - a certificate that says it is a CA and is shown as the server's own, under another CA
  - a CA with a secp256k1 key
  - a server that offers only old ciphers or key exchanges (TLS 1.2 with CBC ciphers only, RSA key exchange or DHE; P-521, X448 or ffdhe only; an RSA-PSS or Ed448 key; SHA-224): the handshake fails, with no code
  - `NODE_TLS_REJECT_UNAUTHORIZED=0` turns no check off, and options such as `--tls-min-v1.0` in `NODE_OPTIONS` change nothing
- **Six public CAs that Node holds and Rust does not:** Buypass Class 2 Root CA, Buypass Class 3 Root CA, QuoVadis Root CA 1 G3, QuoVadis Root CA 3 G3, DigiCert Trusted Root G4 and Certigna Root CA. A server under one of them is refused until you name the CA in `extraCaFiles`.
- **SOCKS proxies.** With a `socks://` or `socks5://` proxy variable, the `http` kinds go direct in both. For MCP servers, logins and reviewers Node speaks SOCKS with the proxy; Rust refuses the request and says why.

### SQL clients

- **The CA bundle of `psql` and `mysql` with `extraCaFiles`.** Node writes into it its own built-in CAs, those of `NODE_EXTRA_CA_CERTS`, the system's and yours. Rust writes all but the built-in ones. Example: a server with a public certificate on a machine whose own CA store lacks that root: `psql` trusts it with the bundle of Node, not with that of Rust. The TLS connections of ksproxy itself trust the built-in CAs in both.

### MCP and logins

- **An MCP server whose message is very deep or holds a huge number.** A message with 128 levels of arrays and objects or more, or with a number too large for a double, counts as a line that is not JSON: the call ends with `the MCP server sent a line that is not JSON`, and such a tool list makes the target fail to open. Node reads it, and only leaves out a tool whose schema is deeper than 64 levels. Example: one tool with a schema nested 200 deep. A very deep `mcp-tools.json` (128 levels) gives the agent no direct tool at all; `mcp_call` still reaches the tools.

## Rare

### Rules

- **Limits of `regex(...)` rules.** Refused when the inventory is read, where Node takes them: groups more than 250 deep, and more than 65,535 repeated parts. Examples: 300 groups inside each other; `a?` written 66,000 times.
- **A rule too big for the engine of Node** is taken there and every match then fails: such an allow rule matches nothing, and such a block rule stops every call. Rust runs the rule as written. Example: the block rule `regex(rm ` + 4,500 times `.{3}` + `|zzz)` stops `ls` in Node and not here.
- **A thousand or more groups that may be left out.** In a `regex(...)` rule with 1,000 or more groups or spaces in a row that may be left out, Rust names no word beside them. In a block list it can so let through a call that Node stops; in an allow list it can refuse one that Node allows. Example: the block rule `regex(` + 1,100 times `(?:a )?` + `--force)` stops `x --force` in Node and not here.
- **A group name written twice,** as `(?<a>(?<a>x)|y)`: Rust and Node 26 refuse the rule, Node 24 takes it.
- **A group with the flag `i`,** such as `(?i:drop)`, is taken. Node versions 24 and 25 refuse it since 0.25.1; Node 26 takes it.
- **Slow rules before a request with a body.** To say "a JSON body is needed", ksproxy matches the rules a second time. Rust stops that second pass 400 ms after the decision began and keeps the first text. The request is refused in both. Example: 20 slow rules before `POST /api +body`, and `POST /api` with no body.
- **Refusals of SQL statements in the rule tester.** Where a statement ends before the word that the refusal is about, Node shows an error of its own and Rust the reason, without a mark. Both refuse. Example: the postgres statement `copy t to`, the sqlite statement `.`.

### Files and inventory

- **Text with half a surrogate pair** (such as `"\ud800"`), numbers too large for a double (`1e400`) and 128 or more levels of arrays and objects are not read here; Node reads them.
  - As input it is refused as not valid. Example: `{"command":"echo \ud800"}`; `{"a":"\ud800","a":1}`, of which Node keeps only the second value.
  - An inventory file is refused: `list` says `is not valid JSON`, without line and column, and `validate` and `doctor` that the credential variables cannot be named. Node accepts it or refuses it with another text. Example: a field nested 200 deep, where Node says `unknown key "x"`.
  - Such a file of another project counts as unreadable: no local target opens and no port of a kind or port forward until it is put right. With 128 levels or such a number (this project's file too) ksproxy cannot name its credential variables: it runs no credential command, `validate` ends without a row and `doctor` before its targets, with `ksproxy: the credential variables of every inventory cannot be named: ...`. A `session.json` of another project that cannot be read so counts as unreadable for the ports.
  - Where ksproxy cuts a text inside such a pair, or an MCP server does, the half shows as U+FFFD. Example: an unknown server name of 40 emoji, cut in the log line. A tool of a server whose schema then holds U+FFFD outside a description or title is left out, also one that really has that character there.
- **A home folder that is set but empty** (`HOME=`): Node takes it, so `~/.config/ksproxy` is a folder under the working one. Rust takes the home folder of your user in the system. Example: `HOME= ksproxy init`.
- **Dates in another form than ISO 8601** are not read. ksproxy writes only ISO; Node also reads older forms. It shows in: a log line (`--:--:--`; on the web page not counted), `listen.json` (status shows no listener), a remembered browser login (counts as none, the next start logs in again), and the `Retry-After` of an MCP server (no time is named; Node says `retry after 0 seconds` for `-1`). Example: `Tue, 22 Dec 2026 10:00:00 GMT`. The hour of an old date can differ on a machine whose time zone data differs from that in Node.
- **A machine without time zone files:** `TZ=Europe/Paris` shows UTC in the times of a log line, Node the right hour.
- **A time without a zone** in the log, in the hour before a change of the clock, is read one hour off. ksproxy writes none.
- **A log after a write that stopped half way** (full disk, kill): Node writes the next line behind the half one and loses both. Rust starts a new line and loses only the half one.

### Start and the screen

- **A server name that is not ASCII, after a reconnect.** `start` compares the server of a `uriEnv` target to say when a reconnect goes to another one. Rust does not turn such a name into its punycode form, so `now connects to another server` can show where Node shows none. Example: `ÄB.example` and `xn--b-zfa.example`.
- **A terminal that fails at a question** (the window is closed while a passphrase is asked): Node ends with the error of the system, Rust takes the question as cancelled.
- **A terminal that refuses raw mode when `start -i` opens its screen** (no working terminal does): Node ends the screen as at a hang-up, Rust says `error:` and `start` ends with 1.
- **The window is resized, with output and errors on two terminals.** `start` rewrites a STARTED row in place only while its window was not resized. Rust cannot tell which window was, so it writes the result as a new row on both.
- **The `-v` line when a server never sends the body of its first answer:** Node writes `answer cut off`, Rust `no answer within N s`.
- **A stop while several projects fail.** When two projects fail at the same moment, Rust can stop the second before it wrote the `SKIPPED` row of its target, so its reason is not shown. The `CLOSING` rows of the projects come in any order. Example: `start --project shop,ops --all` with both servers down.
- **A port of your own with no free file descriptor:** a new connection waits and is served once one is free; Node closes it at once. Example: `ulimit -n 64` with every descriptor taken.

### The web page

- **A file too deep or with too large a number** (128 levels, `1e400`): the page takes such a `session.json` as no session, passes over such a line of the log and lists no target of such an inventory. Node shows them (every value of the inventory as `[hidden]`). The page shows less, never more.
- **A request that does not arrive whole** is answered 400 after 10 s; Node can wait up to 40 s.
- **A browser that closes its sending side** after a rule test still gets the answer; from Node it gets nothing. A tab that reads gets a burst of changes of 12 MB whole, where Node can cut it.
- **A page process that stops reading** is ended a little earlier than by Node.

### The commands

- **A program that a call ran and that became another user** (`sudo`) refuses the signal that ends the run, and the run ends with `kill EPERM`. Rust then stops reading it, so a program that still writes ends at its next line; Node keeps it. Example: `sudo tail -f log` ends with the next line of the log here and stays in Node.
- **A program that leaves a folder it may not read** in its working folder (`mkdir x; chmod 000 x`): Node answers with an error in place of the result; Rust removes the folder and gives the result.
- **A program of your own that talks to the sockets** (`call-sock`, `ctl-sock`) and shuts its sending side right after the request can get another answer: Node still sends a refusal that needs no waiting, where Rust can send nothing. If it closes right after a whole request, Rust still runs the call; Node may not. ksproxy itself does neither. Example: the line `{"cmd":"x"}` to `ctl-sock` with the sending side shut: Node says `the request could not be read`, Rust nothing.
- **A program or a path with a byte 0:** neither starts it, with other words. Node repeats the argument, Rust says `nul byte found in provided data`.
- **Output of `ssh` that nobody reads, when `ssh` fails:** Node drops up to about 60 kB at once; Rust keeps it until it is read.

### http and TLS

- **Proxies.** An address that Node cannot read, or of another scheme than http and https, stops Node at its start; here each request that would use it fails. The proxy variables are read as Node 26 reads them, at the first request. A login with a password and no user name is sent here and by no Node. An `https://` proxy given as an IP address works here. `NO_PROXY` keeps from the proxy what Node 24 keeps and also what Node 26 keeps. A proxy that answers CONNECT with odd first lines, or sends bytes with its answer, can be taken by one and not by the other.
- **Odd replies of a server.** More than 100 early replies (1xx), or more than 64 KiB of them, end as `the service could not be reached`; Node waits until the time is over. Rust takes a few odd forms of a reply that Node refuses (the same length twice, a bare line feed as line end) and refuses a few that Node takes (HTTP/1.0 with `chunked`, `HTTP/2.0` or `0.9` as version). A header name of digits only goes out in its place, in Node before `host`. Node counts the blanks behind a header value in its limit of 16 KiB; Rust does not.
- **Damaged or unusual compressed replies** (gzip, br, zstd): Rust can read a little more or a little less than Node before it says `the reply was cut off`, and limits the work of one reply to 64 times the output limit; a gzip part with another method than deflate is `the reply was cut off` here. Example: the single byte `x` marked as gzip. A zstd reply can hold up to its window (at most 128 MB) in memory until it ends. A piece of a compressed body that unpacks to more than 128 MB is a failure for MCP servers, logins and reviewers.
- **Requests to MCP servers, logins and reviewers:** a text body without a type goes out without one (Node adds `text/plain`), each request has its own connection, and a body without a length that ends in a reset counts as broken off (Node takes it as whole). A damaged chunk size is given a reason, some words of a `connection` header are taken differently, and `sec-fetch-mode` and `proxy-connection` in CONNECT are as Node 24 sends them.
- **More about certificates.** Refused here and taken by Node: a certificate with a critical `policyConstraints`, `inhibitAnyPolicy`, `nsCertType` or `ipAddrBlocks`; a middle certificate with a serial number over 20 bytes; a certificate that is no strict DER. Of two CAs with one name, Rust refuses the server if either of them may not sign, and Node accepts it if the one that signed may. A name written in another string type than in the CA is found for a CA of `extraCaFiles` or the system, not for a middle certificate or a built-in root.
- **Taken here and refused by Node:** some chains that are whole and may sign but that Node does not build (two middle certificates of one name; a key identifier that names another key; a middle whose issuer only the server sends; a given root that names itself as issuer but was signed with another key), a certificate signed with RSA-PSS, a root of version 1, and some damaged files of `extraCaFiles`.
- **Addresses of odd shapes** are read as Node reads them, but for a few: `file:/%2e/C|/x` and `file:/a.b/%2e%2E/a:/..`, names beyond ASCII (as Node 26 reads them, which differs from Node 24, as `http://1.ل/`), and a path that holds `x0--` to `x9--`.
- **The network listener** takes the requests of a connection one after the other; a client that sends its request and ends its side can get no answer where Node sends one; after `Connection: upgrade` it reads the bytes that follow as the next request; a few broken requests get another status (400, 431) or the status later. A certificate and key that Node takes can be refused: an RSA key under 2048 bits, an Ed448 key, different kinds of certificate and key (`key values mismatch`), a PEM file that begins with a byte order mark. An encrypted key is refused by both with other words. A client needs TLS 1.2, ECDHE and an AEAD cipher.

### MCP and logins

- **A call that nobody ran** (the session ends while it is told to start): the agent gets the same text, and Rust also writes a log line saying it was not sent.
- **A message from the agent that holds half a surrogate pair, 128 levels or a huge number** is answered `-32700 Parse error` and not run. Node reads it and runs the call. No line goes to the log for it.
- **A request to the listener of a browser login with `<` or `>`** in it gets 400 and the wait goes on. A browser writes them as `%3C` and `%3E`, which both read.

### Kubernetes

- **The proxy port is looked at again** right before `kubectl proxy` starts: `port 8001 is already in use`. A proxy that has ended when its first answer is there `did not start`.
- **A `regex(...)` rule that needs a huge sample** (over a million characters) or half a surrogate pair opens no path of the proxy, where Node opens one.
- **Several callers that wait for one proxy** are answered in no fixed order.
- **The stop of a session** waits up to 1 s more for the calls that it stopped, so that their end is in the log.

## Only after an edit of ksproxy's own files, or in a broken session

ksproxy never writes what these need.

- **A target of an edited `session.json`** that no inventory gives (a list of rules that is a text and not `"any"`, a rule that is a number, a port or host of the wrong form, a local target without a folder, a `block` or `bootstrap` of another kind) can be refused here where Node goes on with what it holds, or fails with an error of its own. Rust writes the refusal to the log. Example: `"allow": ["select ...", 5]` on a postgres target refuses `select 1` here and not in Node. What is listed for the agent from such a target can differ too.
