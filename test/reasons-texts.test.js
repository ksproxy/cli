import { test } from 'node:test';
import assert from 'node:assert/strict';
import { REASON_TEXTS } from '../src/texts/reasons.js';
import { sayText } from '../src/texts/say.js';
import { bare } from '../src/log/log-read.js';
import { hideRoute } from '../src/ports/portforward.js';
import { REASONS, isFixedReason, slowReason } from '../src/kinds/engines/pod-stream.js';
import { reasonOf } from '../src/kinds/engines/doctor.js';
import { blockRefusal } from '../src/rules/block.js';
import { judge } from '../src/rules/review.js';
import { ruleOf } from '../src/web/tally.js';
import { agentMdText } from '../src/cli/agent-md.js';

// The words of the refusals and run-time reasons of the engines, the rules, the server and the port forwards, and the
// code that reads some of them as data.

test('each reason of src/texts/reasons.js says these words', () => {
  assert.deepEqual({ ...REASON_TEXTS }, EXPECTED);
});

// The name of a server must stay hidden on a screen and on the web page, in a whole line and in one cut with "…".
test('bare names no server in any reason that holds one', () => {
  const [first, second] = ['zzmark1', 'ops@zzmark2.example.com'];
  const text = sayText('rsnSameSocket', { first, second });
  for (const shown of [text, `ssh tunnel: ${text}`, `${text.slice(0, text.indexOf(second) + 8)}…`, `${text.slice(0, text.indexOf(first) + 4)}…`]) {
    for (const key of ['message', 'reason', 'short']) assert.doesNotMatch(bare({ [key]: shown })[key], /zzm/, shown);
  }
  assert.equal(bare({ reason: text }).reason, 'the shared connections of two tunnels would use the same socket; write one of them in another form');
});

// hideRoute must show no word of a new route reason that it did not show of the text before.
test('hideRoute shows no name in a new route reason that it hid in the text before', () => {
  const shownNames = (said, names) => names.filter((name) => said.includes(name));
  const names = ['zzsingle', 'zz-dash_1', 'zz.example.com', '192.0.2.7', 'ops@zzhost', 'zzhost:22', '[2001:db8::7]', 'zzend_'];
  for (const first of names) {
    for (const second of names) {
      const before = `the shared connections to ${first} and ${second} would use the same socket; write one of them in another form`;
      const after = sayText('rsnSameSocket', { first, second });
      const old = shownNames(hideRoute(before), names);
      assert.deepEqual(shownNames(hideRoute(after), names).filter((name) => !old.includes(name)), [], after);
    }
  }
});

test('hideRoute keeps each new fixed route reason of the forwards and of ssh as it is', () => {
  const fixed = [
    slowReason(10000), slowReason(4000), slowReason(1000), REASONS.forbidden, REASONS.noPort, sayText('rsnSshSignal', { signal: 'SIGTERM' }),
  ];
  for (const reason of fixed) assert.equal(hideRoute(`the forwards of k8s-dev: ${reason}`), `the forwards of k8s-dev: ${reason}`);
  // The word after "server" is hidden, as it was in the text before.
  assert.equal(hideRoute(sayText('rsnRunFailed')), 'the route to the server <hidden> or the program there stopped with exit code 255');
});

test('a wait that ended is a fixed reason with its length, so a port says it as it is', () => {
  assert.equal(slowReason(10000), 'the cluster did not answer: timed out after 10 seconds');
  assert.equal(slowReason(1000), 'the cluster did not answer: timed out after 1 second');
  for (const reason of [slowReason(10000), slowReason(1000), slowReason(250), REASONS.forbidden]) assert.equal(isFixedReason(reason), true, reason);
  for (const reason of [`${slowReason(10000)} at web1`, 'ssh: connect to host web1 port 22', 'exit 10', '']) assert.equal(isFixedReason(reason), false, reason);
});

test('the doctor verdict of a new reason is that of the text before', () => {
  assert.equal(reasonOf(sayText('rsnNotReached')), reasonOf('the service could not be reached'));
  assert.notEqual(reasonOf(sayText('rsnNotReached')), null);
  for (const name of ['rsnRunFailed', 'rsnCutOff', 'rsnRedirect', 'rsnRespOverLimit']) assert.equal(reasonOf(sayText(name)), null, name);
});

test('the web page counts a refusal of the reviewer under reviewer, with the words of this and of an older version', () => {
  const answer = (verdict, certainty) => judge({ ok: true, answer: { verdict, certainty, reason: '' } }, ['certain']).short;
  assert.equal(answer('allow', 'likely'), 'reviewer only likely');
  assert.equal(answer('deny', 'certain'), 'reviewer refused');
  for (const short of ['reviewer only likely', 'reviewer refused: no', 'model only likely', 'model refused: no', 'review failed: reviewer did not answer']) {
    assert.equal(ruleOf({ decision: 'refused', short }, null, false), 'reviewer', short);
  }
});

test('the web page counts a block refusal under its rule, by the block[N] of the new reason', () => {
  const block = ['rm ...', 'reboot'];
  const refusal = blockRefusal(['reboot'], block);
  assert.equal(refusal.reason, 'refused for this target by the rule block[1]: reboot');
  assert.equal(ruleOf({ decision: 'refused', short: refusal.short, reason: refusal.reason }, { allow: [], block }, false), 'block[1]');
});

test('the agent guide quotes the cut lines that the tools write', () => {
  const text = agentMdText({ targets: [] });
  assert.ok(text.includes(`KiB: ${sayText('rsnRestNotShown')}\``));
  assert.ok(sayText('rsnEndCut').endsWith('its end is not shown'));
  assert.ok(text.includes('The line then says `its end is not shown`. Make such a call stop on its own'));
  assert.ok(text.includes('never a flag that chooses another cluster'));
  assert.ok(text.includes('If a command you need is refused, say so and ask the user;'));
});

const EXPECTED = {
  rsnNoFileRoots: '{flag} is refused: this target has no "fileRoots"',
  rsnPseudoPath: '{flag} path must not pass through "/proc", "/dev" or "/sys"',
  rsnPathNotFound: '{flag} path not found: "{path}"',
  rsnOutsideRoots: '{flag} path is outside the "fileRoots" of this target',
  rsnRootUnusable: '{flag} is refused: the "fileRoots" folder that holds this path cannot be used: {problem}',
  rsnSecretName: '{flag} is refused: "{name}" looks like a file that holds secrets',
  rsnNotInRoots: '{flag} must name a file or a folder inside the "fileRoots" of this target',
  rsnRefusedForEvery: '{what} is refused for every {word} target, whatever the rules say',
  rsnWhatRefused: '{what} is refused',
  rsnShortMethod: 'method refused',
  rsnShortBody: 'body refused',
  rsnShortChar: 'character {char} refused',
  rsnConnect: 'method CONNECT is refused: ksproxy never sends it, as it asks for a tunnel',
  rsnMethodForm: 'method "{method}" is refused: a method is 1 to 20 letters, and one other than GET, HEAD, POST, PUT, DELETE and PATCH needs a rule that names it',
  rsnPathSpace: 'path must not contain a space or a control character',
  rsnPathStart: 'path must start with "/"; give the path only, the host comes from the target',
  rsnPathQuery: 'path must not contain "?" or "#"; give the query in "query"',
  rsnPathBackslash: 'path must not contain a backslash',
  rsnPathAt: 'path must not contain "@"',
  rsnPathSemicolon: 'path must not contain ";"',
  rsnPathEmpty: 'path must not contain an empty segment: no "//" and no "/" at the end',
  rsnPathDot: 'path must not contain a "." or ".." segment',
  rsnPathEncoded: 'path must not encode "/", "\\", ".", ";", "%" or a control character',
  rsnPathChar: 'path must not contain the character {char}',
  rsnQueryValue: 'the query value of "{name}" must be a string, a number, true or false',
  rsnRequestField: 'the request has an unknown field "{name}": a request has method, path, query and body only',
  rsnBodyNeeded: 'the request needs a JSON body: the rule "{rule}" ends in +body, so it allows this request only with one',
  rsnBodyRefused: 'a body is refused: the rule "{rule}" allows this request only without one, as it does not end in +body',
  rsnMethod: 'method "{method}" is refused',
  rsnQueryOverride: 'the query name "{name}" is refused, as a server may read it as another method',
  rsnGetBody: 'a GET or HEAD request with a body is refused',
  rsnUnderRule: '{what}: the rule "{rule}" {how}',
  rsnCertUntrusted: 'the server\'s certificate is not trusted; set "extraCaFiles", or NODE_EXTRA_CA_CERTS for start, to its CA',
  rsnNotReached: 'the server could not be reached',
  rsnCutOff: 'the answer was cut off',
  rsnRedirect: 'the server answered with a redirect, which is not followed',
  rsnHeaderPurpose: '{field}: this header name is read by ksproxy, the server or a proxy for another purpose than a login; it might not work as you expect',
  rsnHeaderChar: '{name} holds a character that cannot be used in a header',
  rsnSchemeTwice: '{name} already starts with "{scheme}"; the variable must hold the key alone',
  rsnClusterSlow: 'the cluster did not answer: timed out after {n} {n|second|seconds}',
  rsnClusterForbidden: 'the login of the cluster cannot do this; see the role in docs/kinds/kubernetes.md',
  rsnNoServicePort: 'the port was not found in the service',
  rsnRespOverLimit: 'the answer is larger than the output limit',
  rsnRespOverLimitCut: 'the answer is larger than the output limit and was cut off',
  rsnRespType: 'the answer has an unknown type byte 0x{hex}',
  rsnRespDeep: 'the answer is nested deeper than {n} levels',
  rsnRespUnread: 'the answer could not be read: {why}',
  rsnShortChars: 'character refused',
  rsnBracketName: 'a "]" inside a name in square brackets is refused: sqlite has no escape for it and ends the name at the first "]"',
  rsnQuoteName: 'a \'""\' inside a name in double quotes is refused: oracle has no escape for a double quote in a name',
  rsnEscapeString: 'an escape string (E\'...\') is refused; write a plain quoted string',
  rsnUnicodeString: 'a unicode escape string (U&\'...\') is refused; write a plain quoted string',
  rsnUuidSign: 'a "-" right before a uuid is refused: the server may read the sign and the first digits as one number; write a space between them',
  rsnMysqlComment: 'a comment is refused: mysql runs the text of a /*! comment as SQL',
  rsnBackslashOutside: 'a backslash is refused outside a quoted string: the database client reads it as its own command',
  rsnDollarQuote: 'dollar-quoted text is refused; write a plain quoted string',
  rsnDollarSign: '"$" is refused outside a quoted string',
  rsnSquareBracket: '"[" is refused outside a quoted text: a MariaDB server with MSSQL in its sql_mode reads [...] as one quoted name; write a name in backticks',
  rsnOneStatement: 'only one statement is allowed: ";" can only be at the end',
  rsnOracleDash: 'an Oracle statement must not end with "-": sqlplus reads such a line as one that goes on',
  rsnPlsql: 'a PL/SQL block (BEGIN, DECLARE, CREATE of a procedure, function, type, trigger, package, library or Java source, WITH FUNCTION or WITH PROCEDURE) is refused: sqlplus runs one only after a line with "/", so nothing would run',
  rsnDelimiter: 'a line of a mysql statement must not start with "delimiter": the mysql client reads such a line in its own way; write a space before it',
  rsnRestLast: '"..." must be the last word of the rule',
  rsnQuotedBackslash: 'a backslash inside a quoted text is refused: {why}',
  rsnPrefixed: 'a prefixed string ({prefix}...) is refused; write a plain quoted string',
  rsnNumberWord: 'a number that touches a word is refused: "{word}"; write a space after the number, or, when it is a name, quote it with {quotes}',
  rsnCommentIn: 'a comment is refused in {where}',
  rsnCharOutside: 'character {char} is refused outside a quoted text',
  rsnCqlStatement: 'a CQL statement',
  rsnTsqlStatement: 'a T-SQL statement',
  rsnOracleStatement: 'an Oracle statement',
  rsnZshWord: 'a word of a command on a server must not start with "=" or contain "==" or ":="',
  rsnRunJump: 'a jump of a run cannot use -J or "ProxyJump"; list each server in "jumps" instead',
  rsnSshSignal: 'ssh stopped with signal {signal}',
  rsnRunFailed: 'the route to the server failed, or the program there stopped with exit code 255',
  rsnSameSocket: 'the shared connections to "{first}" and "{second}" would use the same socket; write one of them in another form',
  rsnStringLater: '{name} holds a connection string in a form that ksproxy does not read; use a URL, or "host" with "credentials.user" and "credentials.password"',
  rsnStringNoUser: '{name} names no user; the target needs "credentials.user" and "credentials.password"',
  rsnStringNoPassword: '{name} holds no password; add "credentials.password" to the target',
  rsnStringUserAlone: '{name} names a user without a password; add "credentials.password" to the target',
  rsnStringScheme: '{name} does not hold a connection string that starts with {schemes} (each as "scheme://")',
  rsnStringOption: '{name} sets the option "{option}", which ksproxy does not take from a string',
  rsnChannelBinding: '{name} sets the option channel_binding to a value that ksproxy does not know; use "require", "prefer" or "disable"',
  rsnRequireAuth: '{name} sets the option require_auth to a value that ksproxy does not know; list "password", "md5", "gss", "sspi", "scram-sha-256" or "none", each once, with a "!" in front of all of them or of none',
  rsnGssRequired: '{name} sets the option gssencmode to "require", which ksproxy does not take from a string; for an encrypted connection set "tls" on the target',
  rsnNotHeld: 'this server does not hold read-only; use an account that can only read',
  rsnCaFile: '"caFile" is not a file that can be read: "{file}"',
  rsnForwardHost: 'the host in "to" of the port forward "{name}"',
  rsnRetryAfter: ', retry after {n} {n|second|seconds}',
  rsnMcpCutOff: 'the answer of the MCP server to {what} was cut off',
  rsnMcpHeaderName: 'ksproxy cannot send this call: the MCP server wants {what} in a header, but the header name it gives is not 1 to 64 letters, digits, _ or -',
  rsnMcpHeaderValue: 'ksproxy cannot send this call: the MCP server wants {what} in a header, and its value is not printable ASCII of at most 1000 characters without a space at the start or at the end',
  rsnMcpArgument: 'the argument "{name}"',
  rsnMcpNotReady: 'the MCP server was not ready: timed out after {n} {n|second|seconds}',
  rsnMcpNoAnswer: 'the MCP server did not answer: timed out after {n} {n|second|seconds}',
  rsnCharRefusal: 'character {char} is refused: this target only accepts plain commands made of letters, digits and _ @ % + = : , . / - (no quotes, pipes, redirects or shell syntax)',
  rsnDashCommand: 'command must not start with "-"',
  rsnNamingSlow: '{refusal}. The naming of the words of this decision timed out after {n} milliseconds, so the rule "{rule}" named nothing',
  rsnRuleSlow: '{refusal}. The rule "{rule}" timed out after {n} milliseconds on this command, so it was treated as not matching',
  rsnBlockLong: 'refused for this target: the command is longer than {max} characters, so the rule block[{i}] "{rule}" counts as matching',
  rsnBlockUntried: 'refused for this target: the rule block[{i}] "{rule}" cannot be tried, so it counts as matching',
  rsnBlock: 'refused for this target by the rule block[{i}]: {rule}',
  rsnBlockSlow: 'refused for this target: the rule block[{i}] "{rule}" timed out after 100 milliseconds on this command, so it counts as matching',
  rsnReviewerSilent: 'reviewer did not answer',
  rsnReviewerOnly: 'reviewer only {certainty}',
  rsnReviewerRefused: 'reviewer refused',
  rsnHiddenReason: 'refused: the reason names a field of this target, so it is not shown here',
  rsnSessionSlow: 'the session did not answer: timed out',
  rsnTokenUnread: 'the token file could not be read',
  rsnHostHeader: 'the HTTP Host header does not name this listener',
  rsnListenForm: '--listen: write HOST:PORT, such as "192.168.1.20:7443", or "[fd00::5]:7443" for IPv6',
  rsnListenZone: '--listen: only a link-local IPv6 address takes an interface after "%", such as "[fe80::1%en0]:7443"',
  rsnListenNeedsZone: '--listen: a link-local IPv6 address needs its interface after "%", such as "[fe80::1%en0]:7443"',
  rsnListenPublic: '--listen: "{host}" is not a loopback or private address of this machine',
  rsnNotWritten: 'could not write "{file}": {why}',
  rsnNoSession: 'no session is running; ask the user to run "{command}" in a terminal',
  rsnRestNotShown: 'the rest is not shown',
  rsnEndCut: 'the stream did not stop on its own, so its end is not shown',
  rsnTimedOut: 'timed out after {n} {n|second|seconds}',
  rsnBytesOf: '{shown} {shown|byte|bytes} of {total} {total|byte|bytes}',
  rsnUnknownTarget: 'unknown {label}: "{name}"; targets that are open: {list}',
  rsnReconnecting: 'this target is being connected again by the user; try again in a moment',
  rsnForwardIdle: '{section}.{kind} "{name}": no target uses it and it has no "localPort", so it does nothing',
  rsnLocalFolder: 'this target\'s folder is refused; ask the user to run "{command} local {name}"',
};
