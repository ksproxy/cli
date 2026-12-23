# The cases of the JavaScript tests of this part

`http_answers`, `service_answers` and `block_answers` compare the recorded answers of `rust/answers/`, `random` random calls of `decide`
from raw JSON texts with Node (400,000 for http, 350,000 each for elasticsearch and rabbitmq, no difference), `entries` random entries and
targets, broken ones too, through `validate`, `record` and the other functions (about 170,000 for each kind, no difference), `cases` what the recorded answers do not reach.

## test/http-block.test.js

| Case | Covered by |
| --- | --- |
| block is a key of every http kind: a missing list and [] give [], a list is copied, anything else is an error | http_answers, service_answers (recorded calls of the three kinds) |
| a block word rule with an ending is an inventory error, in any letter case and after any white space | http_answers, service_answers (recorded calls of the three kinds) |
| a block word rule that the allow check would refuse for its form is an inventory error, never a rule that matches nothing | http_answers, service_answers (recorded calls of the three kinds) |
| block wins over a matching rule, a rule that names a closed word, "any" and review: blocked, with no unmatched | http_answers, service_answers (recorded calls of the three kinds) |
| a block word rule blocks the request with a body and without one; the method is matched in capitals, as the reader gives it | http_answers, service_answers (recorded calls of the three kinds) |
| a regex block rule sees +body as a word: \+body blocks only a request with a body, and a pattern without it blocks both | http_answers, service_answers (recorded calls of the three kinds) |
| the refusal names the first rule of the list that matches, with the body word or without it | http_answers, service_answers (recorded calls of the three kinds) |
| block is tried after the reader and before every check, fixed refusal and rule | http_answers, service_answers (recorded calls of the three kinds) |
| a slow regex block rule counts as matching, and a request longer than 1000 characters is refused by every regex block rule | http_answers, service_answers (recorded calls of the three kinds) |
| ruleWarnings: the slow block rules, the dead allow rules, and every block rule that can never match | block_answers; http_answers, service_answers (recorded calls of the three kinds) |
| a regex block rule that looks for +key: or +query: is accepted and warned about: those are never words of a request | block_answers |
| a regex block rule that starts with a method in small letters, or a path word without its slash, is warned about only when that is sure | block_answers |
| a block word rule whose path the reader always refuses is warned about; the rest of its form is an error | block_answers |
| the agent is told the block list, and list_targets and the record give it only when it is not empty | http_answers, service_answers (recorded calls of the three kinds) |
| only narrower (a): without block, with [] and with undefined, every decision, warning, note and record is as on the base | http_answers, service_answers (recorded calls of the three kinds) |
| only narrower (b): with a block list, a request is refused with the block text when a rule matches, else decided as without it | http_answers, service_answers (recorded calls of the three kinds) |
| forms on every http kind: the query, letter case of the path and of a percent code, a percent form, and * on every segment | http_answers, service_answers (recorded calls of the three kinds) |
| forms on http: the body of a request is never in the words | http_answers (recorded calls) |
| forms on elasticsearch: actions in a body, index patterns, aliases, _all, comma lists and percent forms of an index | service_answers (recorded calls), random |
| forms on rabbitmq: the default virtual host in either letter case is one word; other virtual hosts, a body and the query are not seen | service_answers (recorded calls), random |
| perform reads the same request as decide, so the block list needs no second check there | send::a_request_that_cannot_be_read_is_not_sent; perform reads with read_request, as decide |
| a regex block rule that writes a "/" inside a segment, two spaces, or an encoded "/" the reader never gives, is warned about | block_answers |
| no warned pattern blocks any request of the table, and the warned regex start patterns neither | block_answers; http_answers, service_answers (recorded calls of the three kinds) |
| rabbitmq: a word rule reads %2f as %2F, a regex rule must write %2F in capitals | service_answers (recorded calls), random |
| forms: a dot at the end of a segment and a format suffix are other words | http_answers, service_answers (recorded calls of the three kinds) |
| a regex block rule with a space before a letter, a digit, "_" or "-" is warned about: after the method, every word starts with "/" or is +body | block_answers |
| regex(DELETE /api/*) blocks only DELETE /api: /* is any number of slashes; write regex(DELETE /api\|DELETE /api /.*) or DELETE /api/... | http_answers, service_answers (recorded calls of the three kinds) |

## test/http-kind.test.js

| Case | Covered by |
| --- | --- |
| http is a brokered kind after the three original kinds and meets the contract | cases::the_http_kind_keeps_the_contract; the list of kinds is the program's |
| an http entry is validated into a target, and every mistake is an inventory error that names the field | http_answers (recorded calls) |
| decide: the rules, a body that needs +body, and a body that is never sent to the reviewer | http_answers (recorded calls), random |
| the opening line, the session record, the secrets and the notes | http_answers (recorded calls) |
| the audit keeps the method, the path and whether a body was sent, and the log line shows them | http_answers (recorded calls) |
| ksproxy check http takes the method, the path and +body as words | http_answers (recorded calls) |
| ksproxy check http says the warnings of the rules and nothing about plain http | http_answers (recorded calls) (ruleWarnings) |
| tools/list: the three original tools always, http_request only when the inventory holds an http target or cannot be read | the program's parts (start, commands, agent), not this crate |
| AGENT.md lists the original tools, and http_request only when the session holds an http target | the program's parts (start, commands, agent), not this crate |
| the usage lists the flags from the list of kinds, a brokered kind on a line of its own, wrapped | the program's parts (start, commands, agent), not this crate |
| without a terminal and without a selection start names --http only when the inventory holds an http target | the program's parts (start, commands, agent), not this crate |
| a session with an http target: rules on the wire, refusals before the service, every audit once, no secret anywhere | send (the wire), http_answers (rules and refusals); the session, audit and log are the program's |
| a secret that could split a header skips the target at open, and an unlisted request goes to the reviewer | cases::open_refuses_a_secret_that_cannot_be_sent_and_keeps_the_target_else; the review is the program's |
| a secret in the path of the base URL, in a rule and in a description: not warned of, hidden in the log, session.json, AGENT.md and answers; sent as written | http_answers (recorded calls) (record, hiddenNow); the session and its log are the program's |

## test/http-named.test.js

| Case | Covered by |
| --- | --- |
| never wider: every built-in refusal stays under every rule form that names nothing, with no reviewer | http_answers (recorded calls), service_answers, random |
| never wider: a regex that writes a word elsewhere, a wildcard next to a literal, or a near name names nothing | http_answers (recorded calls), random |
| elasticsearch: a rule that names every word a fixed refusal tests passes it, and only that refusal | service_answers (recorded calls), random |
| elasticsearch: the words each fixed refusal tests | service_answers (recorded calls), random |
| rabbitmq: publish, get, purge, a write on users and a path outside /api pass when the rule names their words | service_answers (recorded calls), random |
| http: a method, a body on GET and a method override pass when the rule names them | http_answers (recorded calls), random |
| the reader keeps every form check; a method is 1 to 20 letters and never CONNECT | http_answers (recorded calls), random |
| rules: the endings +body, +key:NAME and +query:NAME in any order, and every wrong form an inventory error | http_answers (recorded calls), service_answers |
| matchRequestNamed: the literal words and +body of a word rule, the written words of a regex rule | ksp-base, part engines |
| firstRefusal: a refusal that tests nothing is never passed | service_answers (recorded calls), random |
| a method a rule names is sent as it is, and the reply comes back | send::the_request_the_headers_of_the_target_and_the_reply (the method goes as read_request gives it) |
| a rule that names everything but has the other body form: the refusal says the body keeps the request out | http_answers (recorded calls), random |
| an ending that names nothing a kind refuses is an inventory error that says what can be named | http_answers, service_answers (recorded calls of the three kinds) |
| a real script_score search holds a script key too, so its rule names both | service_answers (recorded calls), random |
| +query:source lets a whole body through the query, unchecked for the keys of the body | service_answers (recorded calls), random |
| a regex rule names two words only when one way of matching writes both | http_answers (recorded calls), random |
| the body reason comes whenever no rule allowed the request, and only when it is true | http_answers (recorded calls), random |
| a refusal names the rule that matched the request and does not name what it tests | http_answers (recorded calls), random |
| a regex rule that matched says it matched, but not in a way that names what is refused | http_answers (recorded calls), random |
| a written word that touches an open part of a regex is not named | http_answers (recorded calls), random |
| the body step tries every way of a regex rule | http_answers (recorded calls), random |
| http: a regex names the method only where it stands alone, and +body only where it writes \+body | http_answers (recorded calls), random |

## test/http-wide.test.js

| Case | Covered by |
| --- | --- |
| every refused name is refused in three letter cases, in headers and in secretHeaders, with the reason of its group | http_answers (validate) |
| two names that differ only in letter case are refused, also across the two fields and beside auth.headerName | http_answers (validate) |
| headers: 1 to 16 entries, each 1 to 256 printable ASCII characters without a space at its ends | http_answers (validate) |
| a plain header that looks like a secret is refused, a weak one loads with no warning, and the value is never named | http_answers (validate, ruleWarnings) |
| auth.scheme with tokenEnv: the scheme is letters and a dash, at most 32, with one space and name= at most; Bearer and Basic say the field to use | http_answers (validate) |
| the engine: the scheme header, the variable that holds the scheme already, the secret headers and the forms to hide | ksp-base, part engines |
| the kind: opening line, secrets with each variable once, record with names only, open | http_answers (recorded calls) |
| on the wire: the scheme, the secret headers and the plain headers are sent; accept takes the place of ksproxy's own; nothing goes to another host after a redirect | send::the_request_the_headers_of_the_target_and_the_reply, send::each_auth_form_is_on_the_wire_as_one_header, send::a_redirect_is_not_followed_and_no_header_goes_there |
| a variable that already starts with the scheme, or holds a line end, skips the target and names the variable only | http_answers (recorded calls) (open) |
| no marker secret in the terminal, the log, session.json, AGENT.md, any answer or error: start, calls, errors, refusals, doctor, check, secrets, reconnect, list_targets | send (no secret in a reply about a redirect or in a doctor line); the terminal, log and session files are the program's |
| send: the headers given are sent as they are, and a header Node would refuse never reaches an error text | ksp-base, part engines (send) |

## test/http-engine.test.js

| Case | Covered by |
| --- | --- |
| readRequest gives the method, the segments, the query and the body as sent | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| readRequest refuses every hostile path with its short text | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| readRequest refuses a bad request, method, query or body with its short text | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| requestWords: the method, one word per segment with its slash, and +body when a body is sent | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| reviewWords: the words of the rules, then one word per query name with its value, encoded as on the wire | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| requestRefusal refuses a query name that can change the method on the server, in any letter case, unless +query: names it | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| splitRule splits a rule the way a request is split, and gives null for any other form | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| the rules: *, ..., \*, a literal star inside a segment, +body and regex(...) | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| validateBaseUrl is the reviewer URL check, and the base always ends in a slash; http and https for any host | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| buildUrl keeps the host and the base path; a URL that would leave them is refused | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| the auth forms, the variables they name, and the checks on header names and secret values | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| encodedForms gives the base64 credential of basic auth and nothing for the other forms | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| encodedForms gives a bearer token or a header value as it is sent, without the spaces at its ends | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| hideSecrets replaces every value, longest first | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| send: each auth form is on the wire as one header, and no header comes from the agent | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| send: the reply is the status, the content type and the body; other reply headers never show | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| send: httpStatus is the status of every answer that came, and only of those | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| send: a redirect is never followed and is reported as an error, without a second request | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| send: a large reply is cut at the limit, a slow one ends at the time limit, a broken one is reported | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |
| send never reaches the service with a hostile path: the reader refuses each one first | ksp-base, part engines (reader, rules, auth, send, buildUrl); what goes on the wire for the kinds: send |

## test/http-transport.test.js

| Case | Covered by |
| --- | --- |
| the request on the wire: the headers fetch sent, in its order, with connection close and the length of a body | ksp-base, part engines (send) |
| one connection per request: the client ends it after the reply, and no socket stays | ksp-base, part engines (send) |
| a header value that cannot be sent, a port that fetch refused and a closed port: the service could not be reached | ksp-base, part engines (send) |
| the encodings fetch decoded, the last first; an unknown one gives the body as it came; the limit counts decoded bytes | ksp-base, part engines (send) |
| a body that does not decode is cut off; more than five encodings, a HEAD and a 204 as fetch had them | ksp-base, part engines (send) |
| the content type: every value joined, latin1, without control characters; a 1xx, a 101 and odd statuses as fetch had them | ksp-base, part engines (send) |
| the time limit stops a compressed body too, and a stop before the start sends nothing | ksp-base, part engines (send) |
| a connect that gives no socket: the time limit still ends the request, and a socket given late is destroyed | ksp-base, part engines (send) |
| an IPv6 literal host: the Host header keeps its brackets | ksp-base, part engines (send) |
| connect gives the socket the request is sent on: plain, and TLS with the encodings fetch asked for over https | ksp-base, part engines (send) |
| a proxy that refuses CONNECT and keeps the connection, or never answers: no socket outlives send | ksp-base, part engines (send) |
| https: the system CAs and NODE_EXTRA_CA_CERTS are trusted, the host name is checked, ALPN is http/1.1 only | ksp-base, part engines (send) |
| a proxy of the environment is used only when Node is told to, as fetch did | ksp-base, part engines (send) |
| widenNoProxy: a bare name also covers its sub-names, as fetch read NO_PROXY | ksp-base, part engines (send) |
| widenNoProxy: white space separates entries as a comma does | ksp-base, part engines (send) |
| widenNoProxy: a star and a dot cover the name itself too | ksp-base, part engines (send) |
| widenNoProxy: a bracketed IPv6 entry also without its brackets, as Node compares it | ksp-base, part engines (send) |
| widenNoProxy: a value without an entry stays as written, so Node reads it as it read the original | ksp-base, part engines (send) |
| NO_PROXY with a bare name: the name and its sub-names go direct, http and https | ksp-base, part engines (send) |
| NO_PROXY as fetch read it on the wire: entries split by white space, and a star entry covers the name itself | ksp-base, part engines (send) |
| NO_PROXY [::1]: a target on [::1] goes direct | ksp-base, part engines (send) |
| a blank no_proxy stays blank: Node does not fall back to NO_PROXY, and the target goes to the proxy | ksp-base, part engines (send) |
| a header name that the transport also sets is sent once, with the credential | ksp-base, part engines (send) |
| a proxy with a login: plain http sends proxy-authorization, and its login is hidden in the reply | ksp-base, part engines (send) |
| a proxy login: never the user name alone, always the base64 Node sends, the password from 8 characters on | ksp-base, part engines (send) |
| the login of every proxy variable is hidden, percent-decoded, and an address that is not a URL is passed over | ksp-base, part engines (send) |
| widenNoProxy: a star and a dot give the shorter form only for a plain name | ksp-base, part engines (send) |
| NO_PROXY .name:port and *.name:port: the name itself on that port goes direct, a sub-name still goes to the proxy | ksp-base, part engines (send) |
| the proxy variables as fetch chose them: a lower-case one that is set counts alone, and https takes the http proxy | ksp-base, part engines (send) |
| a proxy login that is only a user name: the user name is hidden from 8 characters on | ksp-base, part engines (send) |
| a header that Node refuses when the request ends: the socket is destroyed at once, with or without connect | ksp-base, part engines (send) |

## test/http-tunnel.test.js

| Case | Covered by |
| --- | --- |
| tunnelTo: the host and port of the URL, the default port of the scheme, an IPv6 host in brackets | http_answers, service_answers (tunnelTo) |
| connectOf: nothing for an entry without a tunnel, so that a target without one connects as before | ksp-base, part engines (send takes the tunnel of the opened target) |
| a call through a tunnel sends what a direct call sends but for the Host header, which names the real host | send::a_call_through_a_tunnel_names_the_real_host |
| the doctor of elasticsearch and rabbitmq works on the entry of the trial, { kind, target } and the tunnel | send::the_doctor_of_elasticsearch, send::the_doctor_of_rabbitmq (the same code with a tunnel: opened.tunnel) |
| https through the tunnel: the certificate is checked against the real name, and nothing is sent to a server that fails it | tls_trusted::a_certificate_for_another_name_is_refused_with_a_trusted_root, tls_refused::an_untrusted_certificate_is_refused_before_anything_is_sent |
| the server name of tunnelConnect is the host of the request, never sent for an address | ksp-base, part engines (http::tls: no server name for an address) |
| connect() that throws is a clean failed call and a failed check, with no unhandled rejection | reach::a_tunnel_with_no_answer_in_time_no_stream_or_a_stop_before_it; send: ksp-base, part engines |
| a header that cannot be sent makes no stream, or one that is destroyed at once | ksp-base, part engines (send) |
| a stream that ends early or fails ends the call at once with the fixed text, plain and with TLS, and no child is left | reach (the check); send: ksp-base, part engines |
| a reply that breaks, a redirect and the read limit destroy the stream and leave no child | ksp-base, part engines (send) |
| the time limit and the stop signal destroy the stream and leave no child, plain and with TLS | reach; send::a_large_a_slow_and_a_silent_reply_end_at_their_limits, send::a_call_that_is_dropped_closes_its_socket |
| the http doctor through a tunnel: OPTIONS * over plain http, the handshake over https, and each way it fails | reach::through_a_tunnel_over_plain_http, reach::a_tunnel_with_no_answer_in_time_no_stream_or_a_stop_before_it, reach::a_check_that_is_dropped_closes_its_socket; https: reach::no_handshake_in_time_and_a_stop, reach::a_server_that_speaks_no_tls_fails_the_handshake; a handshake that passes or fails on the name: tls_trusted |
| a proxy of the environment is never used through a tunnel, even when Node is told to use one | ksp-base, send::tests::a_host_of_no_proxy_is_asked_direct_and_a_tunnel_never_uses_a_proxy |
| a real start of a tunnelled target of each kind: the trial, then calls; nothing of the route in a file, a list or an answer | the program's parts (start, commands, agent), not this crate |
| a trial that fails skips the target with the layer: the route, or the service | the program's parts (start, commands, agent), not this crate |
| ksproxy doctor on a tunnelled target of each kind passes | the program's parts (start, commands, agent), not this crate |
| secrets and hidden forms are the same with a tunnel and without one | http_answers, service_answers (secrets, hiddenForms take no tunnel) |

## test/http-vhost.test.js

| Case | Covered by |
| --- | --- |
| the reader with the option off refuses a whole %2F segment in both letter cases, wherever it is | ksp-base, part engines; rabbitmq: service_answers, random |
| the reader with the option on accepts a whole %2F or %2f segment, kept as written | ksp-base, part engines; rabbitmq: service_answers, random |
| every other encoded form stays refused with the option on and off, in both letter cases, at every place | ksp-base, part engines; rabbitmq: service_answers, random |
| the option changes nothing else the reader refuses | ksp-base, part engines; rabbitmq: service_answers, random |
| requestWords gives a whole %2F segment as the word /%2F, whichever case was written | ksp-base, part engines; rabbitmq: service_answers, random |
| splitRule accepts a whole %2F segment only with the option, as the word /%2F | ksp-base, part engines; rabbitmq: service_answers, random |
| a rule names %2F literally, a star matches it as one segment, and three dots cover it | ksp-base, part engines; rabbitmq: service_answers, random |
| buildUrl keeps a whole %2F segment as written, not decoded and not encoded twice, under the base path | ksp-base, part engines; rabbitmq: service_answers, random |
| the request line on the wire carries the segment exactly as the agent wrote it | ksp-base, part engines; rabbitmq: service_answers, random |

## test/extra-ca.test.js

| Case | Covered by |
| --- | --- |
| caSigned gives a made-up root CA and a certificate for the host that it signed, and no more | a helper of the JavaScript tests, not of ksproxy |
| with the default CAs, every kind refuses the server as untrusted, directly and through a tunnel, before it sends anything | tls_refused::an_untrusted_certificate_is_refused_before_anything_is_sent, tls_trusted::every_kind_trusts_the_server_directly_and_through_a_tunnel (the kinds of this part; redis and mcp are other parts' kinds) |
| after applyExtraCas with a file that holds the proxy CA, every kind trusts the server, directly and through a tunnel | tls_refused::an_untrusted_certificate_is_refused_before_anything_is_sent, tls_trusted::every_kind_trusts_the_server_directly_and_through_a_tunnel (the kinds of this part; redis and mcp are other parts' kinds) |

## test/extra-ca-env-proxy.test.js

| Case | Covered by |
| --- | --- |
| the extra CAs are trusted inside the CONNECT tunnel of a proxy of the environment, and only they make the service trusted there | tls_trusted::the_extra_cas_are_trusted_inside_the_tunnel_of_a_proxy |

## test/doctor-hooks-services.test.js

| Case | Covered by |
| --- | --- |
| elasticsearch: GET /_cluster/health and the status of the cluster, with the credential and nothing else | send::the_doctor_of_elasticsearch |
| elasticsearch: an API key target sends the key, and the rules of the target are not involved | send::the_doctor_of_elasticsearch |
| elasticsearch: a refused credential gives the status and says authentication failed, and an echo of the credential is not shown | send::the_doctor_of_elasticsearch |
| elasticsearch: another status, a redirect and an answer that is not the health report fail with the status only | send::the_doctor_of_elasticsearch |
| elasticsearch: a host that is down, a time-out and Ctrl-C fail with a short reason | send::a_doctor_with_no_service_no_answer_or_a_stop |
| rabbitmq: GET /api/whoami, and a fixed detail that never names the user the server reports | send::the_doctor_of_rabbitmq |
| rabbitmq: whatever name the server reports, a secret, a control character or a long one, the detail is the same | send::the_doctor_of_rabbitmq |
| rabbitmq: a refused login, a wrong answer, a host that is down and a time-out fail clearly | send::the_doctor_of_rabbitmq, send::a_doctor_with_no_service_no_answer_or_a_stop |
| an http reply that is larger than the read limit is cut, so it is not the report expected | send::the_doctor_of_elasticsearch |
| redis: PING after the login, and nothing else is sent | other parts' kinds |
| redis: a refused login, an error answer, a wrong answer fail without the server text or the credential | other parts' kinds |
| redis: a host that is down, a time-out and Ctrl-C fail with a short reason | other parts' kinds |
| ${kind.key}: select 1 through the client, the credential only in its environment, the stand-in's echo not shown | other parts' kinds |
| ${kind.key}: a wrong password, a refused connection and another exit code fail with a short reason | other parts' kinds |
| ${kind.key}: a client that cannot be started, a time-out and Ctrl-C fail | other parts' kinds |
| postgres and mysql: the check is the same whether the target is read only or may write | other parts' kinds |
| postgres on CrateDB or QuestDB: doctor advises psql 17 when the psql of this machine is older | other parts' kinds |
| mysql on TiDB: a noop implementation answer names tidb_enable_noop_functions and says TiDB then writes all the same | other parts' kinds |
| mongodb: the ping command through the fixed script, the connection string only in the environment | other parts' kinds |
| mongodb: a refused login, a refused connection, another exit code and an unexpected answer fail with a short reason | other parts' kinds |
| mongodb: a client that cannot be started, a time-out and Ctrl-C fail | other parts' kinds |
| kafka: the topics are counted, with the fixed arguments and the client configuration | other parts' kinds |
| kafka: the stand-in client of the other tests lists topics too | other parts' kinds |
| kafka: a refused login, a refused connection and another exit code fail with a short reason | other parts' kinds |
| kafka: kafka-topics missing, a client that cannot be started, a time-out and Ctrl-C fail | other parts' kinds |
| shown: every hidden text replaced, longest first, control characters and runs of spaces made one space, cut at 160 | other parts' kinds |
| every service kind has the doctor hook | the trait Kind has doctor for every kind |
| the http check: a service not reached says the fixed reason that send found, or could not connect without one | ksp-base, part engines (http_verdict) |

## test/elasticsearch-kind.test.js

| Case | Covered by |
| --- | --- |
| elasticsearch is a brokered kind after http and meets the contract | cases::the_elasticsearch_kind_keeps_the_contract; the list of kinds is the program's |
| an elasticsearch entry is validated into a target, and every mistake is an inventory error that names the field | service_answers (recorded calls) (validate) |
| every fixed refusal is refused under rules that do not name it, with its own text | service_answers (recorded calls), random |
| a double slash, an encoded slash or a slash at the end never reaches an OpenSearch admin path | service_answers (recorded calls), random |
| an OpenSearch admin path opens only under a rule that names its segments, as its neighbours do | service_answers (recorded calls), random |
| a wrapper query and a search template hold a whole search as text that the scan of the body cannot read, and open only under a rule that names them | service_answers (recorded calls), random |
| a body sent in the query as source is refused, and so is a method override in the query | service_answers (recorded calls), random |
| what is near a fixed refusal but is not one is decided by the rules | service_answers (recorded calls), random |
| decide: one allowed read for each rule of the example, a body that needs +body, and a body that is never reviewed | service_answers (recorded calls), random |
| the session pieces: opening line, secrets, open, record, messages and the agent notes | service_answers (recorded calls); open: cases |
| the agent notes say how a rule is written, that the query is not matched and what is refused | service_answers (recorded calls) |
| tools/list names the tool only when the inventory holds an elasticsearch target | the program's parts (start, commands, agent), not this crate |
| ksproxy check elasticsearch runs the fixed refusals before the rules | service_answers (recorded calls) (decide, checkInput); the command is the program's |
| a session: every fixed refusal stays away from the service, every audit once, both auth forms on the wire, no secret anywhere | service_answers, random (refusals), send::the_service_kinds_send_their_auth_and_the_path_as_written; the session is the program's |
| a key that could split a header skips the target at open | cases::open_refuses_a_secret_that_cannot_be_sent_and_keeps_the_target_else; service_answers (recorded calls) |

## test/rabbitmq-kind.test.js

| Case | Covered by |
| --- | --- |
| rabbitmq is a brokered kind after elasticsearch and meets the contract | cases::the_rabbitmq_kind_keeps_the_contract; the list of kinds is the program's |
| a rabbitmq entry is validated into a target, and every mistake is an inventory error that names the field | service_answers (recorded calls) (validate) |
| every fixed refusal is refused under rules that do not name it, with its own text | service_answers (recorded calls), random |
| what is near a fixed refusal but is not one is decided by the rules | service_answers (recorded calls), random |
| decide: one allowed read for each rule of the example, and the rest is refused | service_answers (recorded calls), random |
| the session pieces and the agent notes | service_answers (recorded calls) |
| ksproxy check rabbitmq runs the fixed refusals before the rules | service_answers (recorded calls) (decide, checkInput); the command is the program's |
| a session: every fixed refusal stays away from the service, basic auth and none on the wire, no secret anywhere | service_answers, random (refusals), send::the_service_kinds_send_their_auth_and_the_path_as_written; the session is the program's |
| a user name with a colon skips the target at open | service_answers (recorded calls) (valueProblem through open) |

## test/rabbitmq-vhost.test.js

| Case | Covered by |
| --- | --- |
| the fixed refusals of rabbitmq see through a %2F segment, and are not set off by one | service_answers (recorded calls) (fixedRefusals), random |
| decide with the rule GET /api/queues/%2F/* allows the default virtual host and nothing else | service_answers (recorded calls), random |
| a rabbitmq rule may name %2F; an http or elasticsearch rule that names it is an inventory error, as is any rule they cannot match | http_answers, service_answers (validate) |
| elasticsearch and http refuse a %2F segment in the reader, as before | http_answers, service_answers, random |
| the agent notes of rabbitmq say how the default virtual host is written, and elasticsearch says nothing of it | service_answers (recorded calls) (agentSection) |
| ksproxy check rabbitmq allows the default virtual host by its rule and keeps the fixed refusals | service_answers (recorded calls) (decide); the command is the program's |
| a session reads the default virtual host, the fixed refusals never reach the service, and the reviewer sees /%2F | send::the_service_kinds_send_their_auth_and_the_path_as_written, service_answers; the session and the reviewer are the program's |

## test/doctor-hooks-core.test.js (the cases of reach.js)

| Case | Covered by |
| --- | --- |
| http doctor: a host that answers on its port, and no request is sent | reach::a_host_that_answers_on_its_port_and_no_request_is_sent, reach::the_doctor_of_the_http_kind_asks_the_host_of_its_address |
| http doctor: an IPv6 host | reach::an_ipv6_host (skipped where the machine has no IPv6), reach::tests (brackets) |
| http doctor: the host is down | reach::a_host_that_is_down_and_a_name_that_does_not_resolve |
| http doctor: a name that does not resolve has a code in its detail | reach::a_host_that_is_down_and_a_name_that_does_not_resolve |
| http doctor: no answer in time, and Ctrl-C | reach::no_handshake_in_time_and_a_stop (a handshake that is never answered), reach::a_tunnel_with_no_answer_in_time_no_stream_or_a_stop_before_it |
| http doctor: https passes when the handshake works | tls_trusted::every_kind_trusts_the_server_directly_and_through_a_tunnel |
| http doctor: the TLS handshake fails for an untrusted certificate, a wrong name and a plain-text server | reach::a_server_that_speaks_no_tls_fails_the_handshake; tls_refused::an_untrusted_certificate_is_refused_before_anything_is_sent, tls_trusted::a_certificate_for_another_name_is_refused_with_a_trusted_root |
| codeOf shows a code of capital letters, digits and _, and else says error | reach::a_code_is_shown_only_in_its_plain_form (recorded calls) |

## Lines without a test

Line coverage of `cargo test -p ksp-http` is 1,839 of 1,841 lines. The two others:

| Line | Why |
| --- | --- |
| elasticsearch.rs, the end of the walk over a body | a value that is no array and no object was passed over above |
| pattern.rs, one line that the summary of llvm-cov counts | its line listing (`show`, lcov) names no line of this file that did not run |

## test/hidden-forms.test.js (http, elasticsearch, rabbitmq)

| Case | Covered by |
| --- | --- |
| http: the base64 credential that the read limit cuts is never shown in part | `brokered::the_base64_credential_that_a_limit_cuts_is_never_shown_in_part` |
| http: the base64 credential that crosses the visible limit is hidden whole before the cut | the same test |
| http kinds: a credential with spaces at its ends is hidden in the form the server shows back | `brokered::a_credential_with_spaces_at_its_ends_is_hidden_in_the_form_the_server_shows_back` |
| http kinds: a basic user name and password with spaces at their ends are hidden when a server trims them | `brokered::a_basic_user_and_password_with_spaces_are_hidden_when_a_server_trims_them` |

## test/secret-wiring.test.js (http, elasticsearch, rabbitmq)

| Case | Covered by |
| --- | --- |
| a secret in the path of the address is [hidden] in the opening line and the record, sent as written, hidden in answers (each of the three kinds) | `brokered::a_secret_in_the_path_of_an_address_is_hidden_in_what_is_said_sent_as_written_and_hidden_in_answers`; the lines, the record and hiddenNow also in `http_answers`, `service_answers` (recorded calls) |
| http: a name of auth.headerName that changes the method, the path or the host is refused; names read for another purpose get a warning | `brokered::a_header_name_that_changes_the_request_is_refused_and_one_read_for_another_purpose_warns` |
| http kinds: the token after a scheme word, the decoded id and key and the percent forms of a secret are hidden | `http_answers`, `service_answers` (recorded calls of hiddenForms) |

## test/rules-at-kinds.test.js (the services on http)

| Case | Covered by |
| --- | --- |
| the readers of kafka, mongodb, redis, kubernetes, http and the services on http: reader | `rules_at::a_path_that_is_none_is_refused_by_the_reader` |
