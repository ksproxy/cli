import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { sayText } from '../src/texts/say.js';
import { KIND_TEXTS } from '../src/texts/kinds.js';
import command, { TOOL_TEXT } from '../src/kinds/command/index.js';
import elasticsearch from '../src/kinds/elasticsearch/index.js';
import http from '../src/kinds/http/index.js';
import kafka from '../src/kinds/kafka/index.js';
import kubernetes from '../src/kinds/kubernetes/index.js';
import local from '../src/kinds/local/index.js';
import { hideRoute } from '../src/ports/portforward.js';

// The messages of the kinds, by name (src/texts/kinds.js), and the reworded places of their long agent texts.

test('the messages of the kinds read as written here', () => {
  assert.deepEqual(KIND_TEXTS, {
    kndStateFolder: '"{word}" is a path into ksproxy\'s own files, or to a folder that holds them, which is refused: no rule of this target writes it',
    kndStateCluster: '"{arg}" is a path into ksproxy\'s own files, which is refused: no rule of this cluster writes it',
    kndFlagOwnFiles: '{flag}: ksproxy\'s own files are refused',
    kndOwnFiles: 'ksproxy\'s own files are refused',
    kndArgDotDot: 'the argument "{value}" contains ".."',
    kndArgSystem: 'the argument "{value}" goes through a link into /proc, /dev or /sys',
    kndArgLink: 'the argument "{value}" is a link that could not be resolved',
    kndArgExamined: 'the argument "{value}" could not be examined',
    kndNotExamined: 'could not be examined',
    kndArgOutside: 'the argument "{value}" points outside this target\'s folder',
    kndArgProtected: 'the argument "{value}" is, lies inside or contains a path this target protects',
    kndArgSecretName: 'the argument "{value}" names a file or folder that usually holds secrets',
    kndArgOutsidePaths: 'the argument "{value}" is outside the paths this target allows: {paths}',
    kndArgNotPlain: 'the argument "{value}" is not a plain name or path; a wildcard in a local rule only matches those; flags and anything else must be written into the rule literally',
    kndArgTilde: 'the argument "{value}" starts with "~", which a program may read as the home folder of the user; write the path out in full, or use a word rule',
    kndNotReviewable: 'the program "{name}" is not one the reviewer may approve for this target',
    kndArgNeither: 'the argument "{value}" is neither a simple flag nor a plain name or path',
    kndNoTargetFolder: 'this target\'s folder was not found',
    kndFolderMissing: 'folder not found',
    kndSedScript: 'the sed script "{script}" runs a command, or writes or reads a file of its own: no rule of this target names it',
    kndOption: 'the option "{option}" of "{program}" can run other code or reach outside the paths: no rule of this target names it',
    kndRemoteArchive: 'the argument "{value}" holds ":", which "{program}" can read as a remote archive (HOST:FILE): no rule of this target names it',
    kndNotRelative: 'the argument "{value}" is not a plain relative path: a path is made of letters, digits and _ . / - and does not start with / or -',
    kndRuleProgram: 'the command must start with "{program}", the program this rule names',
    kndUnlisted: 'not on the allowlist for this target. Allowed: {rules}; the program "{program}" is not one of its programs: {list}',
    kndFolderUnresolved: 'folder could not be resolved',
    kndFolderBroad: 'folder is too broad: choose a project folder, not "{cwd}"',
    kndFolderNotFoundAt: 'folder not found: "{cwd}"',
    kndNotFolder: 'not a folder: "{cwd}"',
    kndKafkaFirstWord: 'unknown kafka command "{word}": a first word that a rule names must start with a small letter or a digit and hold only small letters, digits and "-"',
    kndClientAtOpen: 'the client {client} was not found when this target opened, so "{word}" cannot be used',
    kndClientNotFound: 'the client {client} was not found, so "{word}" cannot be used',
    kndWriteNotNamed: '"{word}" is a write flag that the rule does not name where it stands; write it at that place of the rule',
    kndFixedOption: '"{word}" changes the server or the client configuration, or names a file, a configuration or a property; a rule must write the option and its value',
    kndClientConfigFile: 'clientConfig "{file}" is not a regular file that exists',
    kndNoClientsOnPath: 'none of the Kafka client programs was found on PATH',
    kndNoClientsIn: 'none of the Kafka client programs was found in "{folder}"',
    kndClientNote: 'the client {name} was not found; calls that need it are refused',
    kndNoTopicsClient: 'the client kafka-topics was not found',
    kndPathNotFound: '{flag} path not found: "{value}"',
    kndNotSingleFile: '{flag} must name a single file inside the configured manifestRoots, not a folder',
    kndFromFileComma: '--from-file takes one path: a comma or a double quote in it is refused',
    kndVerbConfig: 'the "config" command is refused through this proxy: it works on the session file of ksproxy, not on the cluster',
    kndVerbConfigShort: 'verb "config" refused',
    kndVerb: 'the "{verb}" command is refused here: no rule of this target names it',
    kndVerbShort: 'verb "{verb}" refused',
    kndCreateToken: '"create token" is refused here: it would hand out a credential, and no rule of this target names it',
    kndClusterDump: '"cluster-info dump" is refused here: it writes files and dumps cluster state, and no rule of this target names it',
    kndEditLastApplied: '"apply edit-last-applied" is refused here: it opens an editor, and no rule of this target names it',
    kndFlag: 'the flag {flag} is refused here: no rule of this target names it',
    kndFlagShort: 'flag {flag} refused',
    kndSecretResource: 'a secret resource is refused here: no rule of this target names it',
    kndNotReadVerb: 'only read verbs are reviewed, and "{verb}" is not one',
    kndQuerySettings: 'changing the query settings',
    kndRemoveIndex: 'a "remove_index" field in the body, which deletes an index,',
    kndPipelineField: 'a "{field}" field in the body, a search pipeline,',
    kndWrapperField: 'a "{field}" field in the body, a query written as base64 text that is not checked,',
    kndBodyField: 'a "{field}" field in the body',
    kndReadOnlyPath: 'read-only path',
    kndCqlWord: 'a CQL statement must start with a word of letters',
    kndCqlshRun: 'could not run "{program}" --help',
    kndCqlshRunFix: 'ksproxy reads the help of cqlsh to know which program it is; check that "{program}" runs',
    kndCqlshFix: 'ksproxy runs the cqlsh of Apache Cassandra, for ScyllaDB too, not scylla-cqlsh; install it, or name it in KSPROXY_CQLSH',
    kndNotOnPath: 'program "{program}" was not found on PATH',
    kndNotExecutable: 'program "{program}" is not an executable file',
    kndInOwnFolders: 'program "{program}" is inside ksproxy\'s own folders',
    kndCommandOpening: '{program}, {n} fixed {n|argument|arguments}, {env}',
    kndPingTimedOut: 'the ping timed out after {n} {n|second|seconds}',
    kndPingPassed: 'the ping passed',
    kndClusterToken: 'the cluster refused the token',
    kndClusterSilent: 'the cluster does not answer; see "kube-{name}.log"',
    kndProxySilent: 'the proxy does not answer',
    kndProxiesClosed: 'closed {n} proxy {n|process|processes} left by an earlier session',
    kndKubeconfigNotFound: 'kubeconfig not found: "{file}"',
    kndProxyNotStarted: 'kubectl proxy did not start; see "{log}"',
    kndPrintedNothing: ', and printed nothing',
    kndSeeLog: '; see "{log}"',
    kndHeldRule: 'this rule holds "{word}", but not as plain text that stands apart, so no command names it and the proxy keeps {path} closed; if it is meant, write it as plain text, with a plain space, or at the start or at the end of the pattern, on each side, or a plain "," between resources',
    kndGone: 'folder not found',
  });
});

test('a plural of the kinds is real', () => {
  assert.equal(sayText('kndProxiesClosed', { n: 1 }), 'closed 1 proxy process left by an earlier session');
  assert.equal(sayText('kndPingTimedOut', { n: 1 }), 'the ping timed out after 1 second');
  assert.equal(command.openingMessage({ program: '/bin/true', args: ['a'], env: {} }), '/bin/true, 1 fixed argument, no secrets');
});

test('the tool texts say refused', () => {
  const end = 'shell syntax is refused.';
  for (const text of [TOOL_TEXT, local.tool.definition.description, kafka.tool.definition.description]) assert.ok(text.endsWith(end), text);
  assert.ok(kafka.tool.definition.description.includes('The first word chooses the client (topics, '));
});

test('the agent notes of the kinds read with the new words', () => {
  const base = { name: 'web1', description: '', allow: ['get ...'], state: 'up' };
  const has = (kind, target, ...pieces) => {
    const text = kind.agentSection({ ...base, ...target });
    for (const piece of pieces) assert.ok(text.includes(piece), piece);
  };
  has(local, { paths: ['.'], listedPrograms: ['ls'] },
    'the tails of a short flag such as `-ofile`) must not start with `~` and must still pass',
    'these options are refused, also inside a group of short flags or abbreviated:');
  has(http, {}, 'The answer is the status, the content type and the body as text.',
    'no field of the body is refused, so a rule takes no `+key:`.');
  assert.equal(http.tool.definition.inputSchema.properties.body.description, 'A JSON body, only for a request that a rule that ends in +body allows');
  has(kafka, {}, 'The first word chooses the client program: `topics` runs');
  has(kubernetes, { manifestRoots: ['/srv/m'] },
    'no rule opens the "config" command, `--kubeconfig`, ', 'each take one regular file (not a folder) inside: /srv/m');
  has(elasticsearch, {},
    'a body with a field whose name holds `script` in any letter case, or a field `runtime_mappings`, ',
    '`+key:NAME` names a field of the body that holds `script`', 'that body is not checked for those fields.');
});

test('the log of the forwards stays shown in the route of a port forward', () => {
  const why = `the kubectl proxy of the forwards did not start${sayText('kndSeeLog', { log: 'fwd-lab.log' })}`;
  assert.equal(hideRoute(why), why);
  assert.equal(hideRoute(`x${sayText('kndPrintedNothing')}`), 'x, and printed nothing');
  assert.equal(hideRoute('see "web1.example.com"'), 'see <hidden>');
});
