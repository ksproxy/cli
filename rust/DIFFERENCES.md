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
- **A stop before several projects begin.** While `start` of several projects opens the page of `--view`, a stop signal ends the Node process by the signal; at the picker only SIGINT does, and SIGTERM and SIGHUP cancel the picker in both. Where Node ends by the signal, the Rust program ends with the exit code that a shell shows for that (130, 143, 129). Example: `kill -INT` at the picker: a program that waits sees "exit 130" where Node gives "killed by SIGINT".
- **The calls counted at a stop can be more.** Rust reads the log for the last time later than Node does: after the review service is closed and the calls that the stop cut have ended. So it also shows and counts, as `DENIED`, a call that waited for its review (`review stopped`), and the calls that `ksproxy mcp` logs as refused while the stop runs. Example: Ctrl-C while a reviewer has not answered: Node `0 calls: 0 ok, 0 failed, 0 denied`, Rust `1 calls: 0 ok, 0 failed, 1 denied`.

### The web page

- **The page process is locked.** Before it answers the browser it limits itself: it reads only the files and folders that the page shows, writes nothing, starts no program and makes no network connection. Node runs the page with its permission switch, which limits files and programs but not the network. The page of Rust can still connect to unix sockets (files and, before Linux 6.12, abstract ones) of your user: before Linux 7.1 to any of them, from 7.1 on to those in the folders `s` and `p` of ksproxy, `call-sock` beside `ctl-sock` among them; Node does not limit that either. `stat`, `readlink` and an open that only names a file still work on every path, but not the contents of another file. What you see of it:
  - On Linux without Landlock (before 5.13, or switched off) there is no page: `start` says `the page process ended` and works as usual. Node shows the page.
  - On Linux an `inventory.json` that an editor replaces by renaming is no longer read by the page until the next `start`.
  - On Linux and macOS a folder of the page that does not exist is made (mode 700) when the page starts: the state folder, those above it, and `projects`, `session`, `logs`, `p`, `listen` and `s`.
  - A link that leads out of the folders of the page is not followed. Example: `projects` as a link to another folder works; a file in it that is a link elsewhere shows as not there.
- **Full paths of the agent setup.** The view "Full paths" of Node names the program that runs it and its script (one program only for the Node program file). Here it names one program and no script.

### The commands

- **`mcp-template json`.** Node, run from a package or the source, writes `"command": ".../node"` with `"args": ["--disable-sigusr1", ".../ksproxy.js", "mcp"]`. The Rust program writes `"command": ".../ksproxy"` with `"args": ["mcp"]`. A configuration that was made for one does not start the other. The add lines of `mcp-template claude`, `codex`, `gemini` and `cline` differ in the same way: against Node run from source they lack `--disable-sigusr1 .../ksproxy.js`.
- **An output that nobody reads any more.** `ksproxy list | head -1`: Node prints `Error: write EPIPE` with its stack and ends with 1. Rust says nothing and ends with the code of the command.
- **An output that cannot be written.** `ksproxy log > /dev/full`: Node ends with the trace of the error. Rust says `ksproxy: ENOSPC: no space left on device, write` and ends with 1.
- **A SIGINT signal (`kill -INT`, not the Ctrl-C key) at a question of `secrets` or in the picker of `portforward`** ends the Node process by the signal. Rust gives the terminal back and exits with 130.

### http and TLS

- **Certificates and servers that are refused here and taken by Node:**
  - a certificate that names the host only in its common name (CN), or one of version 1
  - a part of a label as wildcard, such as `w*.example.com` for `web1.example.com`
  - an RSA key just under 2048 bits, such as 2047 (much shorter keys are refused by both)
  - a certificate signed with RSA-PSS with a salt longer than the hash (`openssl` with `rsa_pss_saltlen:max`)
  - a certificate that says it is a CA and is shown as the server's own, under another CA
  - a CA with a secp256k1 key
  - a server that offers only old ciphers or key exchanges (TLS 1.2 with CBC ciphers only, RSA key exchange or DHE; P-521, X448 or ffdhe only; an RSA-PSS or Ed448 key; SHA-224): the handshake fails, with no code
  - `NODE_TLS_REJECT_UNAUTHORIZED=0` turns no check off, and TLS options in `NODE_OPTIONS`, such as `--tls-min-v1.0 --tls-cipher-list=DEFAULT@SECLEVEL=0`, change nothing
- **The same holds for `cassandra` and `oracle` with `tls`**, where ksproxy makes the TLS connection for the client, and databases with certificates of their own often have the host in the CN alone. Refused here and taken by Node:
  - with `verify` and `require`: a server that offers only TLS 1.2 with CBC ciphers, RSA key exchange or DHE, or only P-521, X448 or ffdhe; an RSA-PSS or Ed448 key; SHA-224
  - with `verify` also: the host only in the common name (CN), a certificate of version 1, a `caFile` with `BEGIN TRUSTED CERTIFICATE`
  - with `require`, which checks no certificate and takes one of any version and with any extension, as Node does: a key that the crypto library cannot check, so the handshake fails. That is an RSA key under 2048 bits that signs with RSA-PSS (every TLS 1.3 server and most of TLS 1.2; one that signs with PKCS#1 v1.5 and SHA-256 or SHA-512 connects), an RSA key under 1024 or over 8192 bits, an RSA-PSS, Ed448 or secp256k1 key.
- **Six public CAs that Node holds and Rust does not:** Buypass Class 2 Root CA, Buypass Class 3 Root CA, QuoVadis Root CA 1 G3, QuoVadis Root CA 3 G3, DigiCert Trusted Root G4 and Certigna Root CA. A server under one of them is refused until you name the CA in `extraCaFiles`.
- **SOCKS proxies.** With a `socks://` or `socks5://` proxy variable, the `http` kinds go direct in both. For MCP servers, logins and reviewers Node speaks SOCKS with the proxy; Rust refuses the request and says why.

- **The Linux program is built with musl**, where Node uses the C library of the system:
  - With two name servers that disagree (split DNS, a VPN), the C library of the system takes the answer of the first one listed, musl the fastest answer. So each can find a name that the other misses.
  - Of a name with very many addresses fewer are given: 48 of 60.
  - `TZ=EST5EDT`, `CST6CDT`, `MST7MDT` and `PST8PDT` are one hour ahead in winter. 22 other values that were tried are the same.
  - A user known only to a directory service (LDAP, SSSD) gets no home folder here when `HOME` is unset, as musl reads only `/etc/passwd`.

### SQL clients

- **The CA bundle of `psql`, `mysql` and `sqlcmd` (the `mssql` kind) with `extraCaFiles`.** Node writes into it its own built-in CAs, those of `NODE_EXTRA_CA_CERTS`, the system's and yours. Rust writes all but the built-in ones. Example: a server with a public certificate on a machine whose own CA store lacks that root: `psql` trusts it with the bundle of Node, not with that of Rust. The TLS connections of ksproxy itself trust the built-in CAs in both.
- **The reason of a certificate that a relay refuses** (a SQL kind whose client cannot check one: `cassandra`, `oracle`). For a certificate of another host Node lists the names of the certificate; Rust names the host alone. Example: in the `stderr` of a call, Node `Hostname/IP does not match certificate's altnames: Host: db1. is not in the cert's altnames: DNS:web1`, Rust `Hostname/IP does not match certificate's altnames: Host: db1`.
- **Other texts of a relay that fails.** For a certificate that fails for a reason without words of its own here, the `stderr` of a call says `the certificate is refused: ` and a code (such as `UNSPECIFIED`), where Node says what is wrong. Another error of TLS is said in the words of the Rust TLS library.
- **A hint of Node after a relay refuses a certificate** (`cassandra`, `oracle`). After `unable to verify the first certificate` and `self-signed certificate`, Node adds a hint; Rust does not. Only the `stderr` of a call shows it. Example: Node `unable to verify the first certificate; if the root CA is installed locally, try running Node.js with --use-system-ca`, Rust `unable to verify the first certificate`.
- **A server that sends 1 to 4 bytes that are no TLS** and nothing more is said here at once to offer no TLS; Node waits until the time limit.
- **The way out of a certificate that did not verify** (a target without `caFile`, with `extraCaFiles`): Node says `the certificate was checked against the CAs that Node trusts, ...`, Rust `... against the system's CAs, those of NODE_EXTRA_CA_CERTS, ...`.

### MCP and logins

- **An MCP server whose message is very deep or holds a huge number.** A message with 128 levels of arrays and objects or more, or with a number too large for a double, counts as a line that is not JSON: the call ends with `the MCP server sent a line that is not JSON`, and such a tool list makes the target fail to open. Node reads it, and only leaves out a tool whose schema is deeper than 64 levels. Example: one tool with a schema nested 200 deep.

## Rare

### Rules

- **Limits of `regex(...)` rules.** Refused when the inventory is read, where Node takes them: groups more than 250 deep, and more than 65,535 repeated parts. Examples: 300 groups inside each other; `a?` written 66,000 times.
- **A rule too big for the engine of Node** is taken there and every match then fails: such an allow rule matches nothing, and such a block rule stops every call. Rust runs the rule as written. Example: the block rule `regex(rm ` + 4,500 times `.{3}` + `|zzz)` stops `ls` in Node and not here.
- **A block rule with very many groups that may be left out.** Node can need more than 100 ms for it on any command, and then stops the command (`took longer than 100 ms`). The engine of Rust is done in time and decides by what the rule matches, so it lets through what the rule does not match. Example: the block rule `regex(x ` + 1,100 times `(?:a )?` + `--force)` stops `x y` in Node and not here.
- **A group name written twice,** as `(?<a>(?<a>x)|y)`: Rust and Node 26.15.1, the Node of the released program, refuse the rule; Node 24, of the npm package, takes it. So it does not differ from the released program.
- **A group with the flag `i`,** such as `(?i:drop)`, is taken by Rust and Node 26.15.1; Node 24 and 25 refuse it. So it does not differ from the released program.
- **Slow rules before a request with a body.** To say "a JSON body is needed", ksproxy matches the rules a second time. Rust stops that second pass 400 ms after the decision began and keeps the first text. The request is refused in both. Example: 20 slow rules before `POST /api +body`, and `POST /api` with no body.
- **Refusals of SQL statements in the rule tester.** Where a statement ends before the word that the refusal is about, Node says `the check could not be made`; Rust gives the reason and marks the words that are there. Both refuse. Example: the postgres statement `copy t to`, the sqlite statement `.`.

### Files and inventory

- **Text with half a surrogate pair** (such as `"\ud800"`), numbers too large for a double (`1e400`) and 128 or more levels of arrays and objects are not read here; Node reads them.
  - As input it is refused as not valid. Example: `{"command":"echo \ud800"}`; `{"a":"\ud800","a":1}`, of which Node keeps only the second value.
  - An inventory file is refused: `list` and `doctor` say `is not valid JSON`, without line and column, and `validate` too for half a surrogate pair. Node accepts it or refuses it with another text. Example: a field nested 200 deep, where Node says `unknown key "x"`.
  - Such a file of another project counts as unreadable: no local target opens and no port of a kind or port forward until it is put right. With 128 levels or such a number (this project's file too) ksproxy cannot name its credential variables: it runs no credential command, `validate` ends without a row and `doctor` before its targets, with `ksproxy: the credential variables of every inventory cannot be named: ...`. A `session.json` of another project that cannot be read so counts as unreadable for the ports.
  - Where ksproxy cuts a text inside such a pair, or an MCP server does, the half shows as U+FFFD. Example: an unknown server name of 40 emoji, cut in the log line. A tool of a server whose schema then holds U+FFFD outside a description or title is left out, also one that really has that character there.
  - The same where the web page and `start -i` leave a server name out of a line of the log: of a name longer than 300 characters they leave out the first 300, and that can end inside a pair. Example: `the first server `, 299 letters and an emoji: `its first server` and U+FFFD.
- **A home folder that is set but empty** (`HOME=`): Node takes it, so `~/.config/ksproxy` is a folder under the working one. Rust takes the home folder of your user in the system. Example: `HOME= ksproxy init`.
- **Dates in another form than ISO 8601** are not read. ksproxy writes only ISO; Node also reads older forms. It shows in: a log line (`--:--:--`; on the web page not counted), `listen.json` (status shows no listener), and a remembered browser login (counts as none, the next start logs in again). Example: `Tue, 22 Dec 2026 10:00:00 GMT`. The hour of an old date can differ on a machine whose time zone data differs from that in Node.
- **The `Retry-After` of an MCP server** is read here as digits or as an HTTP date. Other forms that Node reads, as `2026-12-22T10:00:00Z` or `-1`, name no time here (Node says `retry after 0 seconds` for `-1`).
- **A machine without time zone files:** `TZ=Europe/Paris` shows UTC in the times of a log line, Node the right hour.

### Start and the screen

- **A server name that is not ASCII, after a reconnect.** `start` compares the server of a `uriEnv` target to say when a reconnect goes to another one. Rust does not turn such a name into its punycode form, so `now connects to another server` can show where Node shows none. Example: `ÄB.example` and `xn--b-zfa.example`.
- **A terminal that refuses raw mode when `start -i` opens its screen** (no working terminal does): Node ends the screen as at a hang-up, Rust says `error:` and `start` ends with 1.
- **The window is resized, with output and errors on two terminals.** `start` rewrites a STARTED row in place only while its window was not resized. Rust cannot tell which window was, so it writes the result as a new row on both.
- **A stop while several projects fail.** When two projects fail at the same moment, Rust can stop the second before it wrote the `SKIPPED` row of its target, so its reason is not shown. Example: `start --project shop,ops --all` with both servers down.
- **A project of several that fails at once.** When its start ends before it waits for anything, as with a broken session folder, Rust can print its lines before the header of the table, where Node prints them after it. Example: `s/p/shop/session` in the state folder is a file: `[shop] ksproxy: ENOTDIR: ...` comes before `KIND  STATUS  NAME ...`.
- **A port of your own with no free file descriptor:** a new connection waits and is served once one is free; Node closes it at once. Example: `ulimit -n 64` with every descriptor taken.
- **A byte that is never valid UTF-8, typed last in a piece of the input of `start -i`** (`C0`, `C1`, `F5` to `F7`): Rust shows `U+FFFD` for it at once, Node with the next byte. Only a text search shows it. Example: `/` and then the byte `C0` alone.
- **An `mssql` target whose working folder cannot be made** (a state folder that cannot be written), at open or in `doctor`: Node gives the system's error, Rust says `this sqlcmd is not Microsoft's Go sqlcmd 1.10.0 or newer`.

### The web page

- **A file too deep or with too large a number** (128 levels, `1e400`): the page takes such a `session.json` as no session, passes over such a line of the log and lists no target of such an inventory. Node shows them (every value of the inventory as `[hidden]`). The page shows less, never more.
- **A request that does not arrive whole** is answered 400 after 10 s; Node can wait up to 40 s.
- **A browser that closes its sending side** after a rule test still gets the answer; from Node it gets nothing. A tab that reads gets a burst of changes of 12 MB whole, where Node can cut it.
- **A page process that stops reading** is ended a little earlier than by Node.
- **The heap of the page process** may hold 256 MiB here and 64 MiB in Node, which counts its heap another way. A page that needs more ends.
- **The page process can signal no other process.** On Linux its lock refuses every signal to another process but signal 0, which asks whether it lives. On macOS its sandbox profile allows signals to the process itself only, so signal 0 to another is refused too, and the page reads that refusal as a process that lives (read in the code, not run on macOS). Node's permission switch does not limit signals.

### The commands

- **A program that a call ran and that became another user** (`sudo`) refuses the signal that ends the run, and the run ends with `kill EPERM`. Rust then stops reading it, so a program that still writes ends at its next line; Node keeps it. Example: `sudo tail -f log` ends with the next line of the log here and stays in Node.
- **A program that leaves a folder it may not read** in its working folder (`mkdir x; chmod 000 x`): Node answers with an error in place of the result; Rust removes the folder and gives the result.
- **A connection to the session that ends in the middle of its acknowledgement,** before the call is let run: both answer `the answer could not be read` and nothing runs. Rust also writes a refused entry to the log, Node writes none.
- **A program of your own that talks to the sockets** (`call-sock`, `ctl-sock`) and shuts its sending side right after the request can get another answer: Node still sends a refusal that needs no waiting, where Rust can send nothing. If it closes right after a whole request, Rust still runs the call; Node may not. ksproxy itself does neither. Example: the line `{"cmd":"x"}` to `ctl-sock` with the sending side shut: Node says `the request could not be read`, Rust nothing.
- **Output of `ssh` that nobody reads, when `ssh` fails:** Node drops up to about 60 kB at once; Rust keeps it until it is read.
- **A credential that holds a NUL character:** Node does not start the client (`could not start the program`); Rust leaves that variable out and starts the client without it. No source of a credential gives such a value today.

### http and TLS

- **Proxies.** The released program runs on Node 26.15.1, and Rust does as that one does; the npm package can run on Node 24. With `NODE_USE_ENV_PROXY=1`, a proxy address that Node does not start with (no scheme as in `proxy:3128`, another scheme than http, https and socks, a path, an address that cannot be read) ends every command with 1, with the same words in Node 24, Node 26.15.1 and Rust; Node prints them with its stack, Rust as one line `ksproxy: ...`. Node 24 starts, where Node 26.15.1 and Rust stop, with `http://1.ل`, and with a bad `%` escape in a user name without a password that only `fetch` reads (`HTTP://%zz@proxy`).
  - With MCP servers, logins and reviewers, an `https://` proxy given as an IP address is reached by Rust and Node 24, never by Node 26.15.1. One given by name is reached by all three.
  - With them, a plain `http` address goes through the proxy as `POST` in Rust and Node 26.15.1, after a `CONNECT` in Node 24.
  - With them, a proxy login with only a user name is sent by Rust and Node 26.15.1, not by Node 24.
  - With them, `NO_PROXY=*.example.com` also keeps `example.com` itself from the proxy in Rust and Node 24; Node 26.15.1 sends it through.
  - The proxy variables are read at the first request. A proxy that answers CONNECT with `HTTP/2.0 200` opens the tunnel in Node and not here.
- **Odd replies of a server.** More than 100 early replies (1xx), or more than 64 KiB of them, end as `the service could not be reached`; Node waits until the time is over. Rust takes a few odd forms of a reply that Node refuses (the same length twice, a bare line feed as line end) and refuses a few that Node takes (HTTP/1.0 with `chunked`, `HTTP/2.0` or `0.9` as version). A header name of digits only goes out in its place, in Node before `host`. Node counts the blanks behind a header value in its limit of 16 KiB; Rust does not.
- **Damaged or unusual compressed replies** (gzip, br, zstd): Rust can read a little more or a little less than Node before it says `the reply was cut off`, and limits the work of one reply to 64 times the output limit. Examples: the single byte `x` marked as gzip; 150,000 empty gzip parts before the text. A zstd reply can hold up to its window (at most 128 MB) in memory until it ends. A piece of a compressed body that unpacks to more than 128 MB is a failure for MCP servers, logins and reviewers.
- **A reply to an MCP server request, a login or a reviewer without a length that ends in a reset** counts as broken off here; Node takes it as whole.
- **More about certificates.** Refused here and taken by Node: a certificate with a critical `policyConstraints`, `inhibitAnyPolicy`, or `nsCertType`; a middle certificate with a serial number over 20 bytes; a certificate that is no strict DER. Of two CAs with one name, Rust refuses the server if either of them may not sign, and Node accepts it if the one that signed may. A name written in another string type than in the CA is found for a CA of `extraCaFiles` or the system, not for a middle certificate or a built-in root.
- **Taken here and refused by Node:** two middle certificates of one name of which the first sent leads to no root; a certificate that names the key of its issuer wrongly; a middle certificate of `extraCaFiles` whose own issuer only the server sends; a root of `extraCaFiles` that names itself as its issuer but was signed with another key; and some damaged files of `extraCaFiles`.
- **Host names beyond ASCII** are read as Node 26 reads them, which differs from Node 24 both ways. Example: `http://1.ل/` is refused here and by Node 26, and taken by Node 24.
- **The network listener:** a client that sends its request and ends its side gets no answer, where Node sends one. A head with a line that is both too long and broken gets 431 (Node 400), a `Content-Length` that is wrong gets its 400 only when its line ends, and a first line with `RTSP/1.0` gets 400 (Node answers it). A certificate and key that Node takes can be refused: an RSA key of 2047 bits, an Ed448 key, different kinds of certificate and key (`key values mismatch`), a PEM file that begins with a byte order mark. An encrypted key is refused by both with other words. A client of TLS 1.2 needs ECDHE and an AEAD cipher.

### MCP and logins

- **A message from the agent that holds half a surrogate pair, 128 levels or a huge number** is answered `-32700 Parse error` and not run. Node reads it and runs the call. No line goes to the log for it.
- **A request to the listener of a browser login with `<` or `>`** in it gets 400 and the wait goes on. A browser writes them as `%3C` and `%3E`, which both read.

### Kubernetes

- **The proxy port is looked at again** right before `kubectl proxy` starts: `port 8001 is already in use`. A proxy that has ended when its first answer is there `did not start`.
- **A `regex(...)` rule that needs a huge sample** (over a million characters) or half a surrogate pair opens no path of the proxy, where Node opens one.
- **Several callers that wait for one proxy** are answered in no fixed order.

## Only after an edit of ksproxy's own files, or in a broken session

ksproxy never writes what these need.

- **A target of an edited `session.json`** that no inventory gives (a list of rules that is a text and not `"any"`, a rule that is a number, a port or host of the wrong form, a local target without a folder, a `block` or `bootstrap` of another kind) can be refused here where Node goes on with what it holds, or fails with an error of its own. Rust writes the refusal to the log. Example: `"allow": "w"` on an ssh target refuses the command `w` here and not in Node. What is listed for the agent from such a target can differ too.
- **An earlier row of `start -i` (key `h`) of a log line whose `ts` is not an ISO 8601 date.** Node reads more forms, so it can show a row where Rust shows none: a text such as `"Dec 22 2026"`, `"2026-12-22 10:00:00"`, `" 2026-12-22"` or `"7"`, a number such as `7` or `0`, a list such as `[7]`. A number of four digits such as `2026` is read as a year by both and gives the same row. A list that holds one ISO date gives a row in both, with `----------` and `--:--:--` here and with the date and time in Node. ksproxy writes only ISO 8601.
