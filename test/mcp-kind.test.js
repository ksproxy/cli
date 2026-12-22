import test, { afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import mcp, {
  connectors, limits, serverEnv, tailLines,
} from '../src/kinds/mcp/index.js';
import { KINDS, kindByCliName, kindByKey, kindByTool } from '../src/kinds/index.js';
import { InventoryError, validateInventory } from '../src/inventory.js';
import { callTool, toolDefinitions } from '../src/tools.js';
import { answerOf } from '../src/kinds/mcp/answer.js';
import { hideSecrets } from '../src/kinds/engines/http.js';
import { checkKind } from './kind-contract.js';
import { startHttpStandIn } from './fixtures/mcp-server.js';
import { waitFor } from './start-helpers.js';
import { tempDir } from './temp.js';

const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));
const SECRET = 'S3cr3t-mcp-token-value-0042';
const W = 'mcp "jira"';
const saved = { ...limits };
const savedConnectors = { ...connectors };

// Every entry a test opened is closed after it, also when the test fails, so that no stand-in outlives the file.
const opens = [];

afterEach(async () => {
  Object.assign(limits, saved);
  Object.assign(connectors, savedConnectors);
  for (const opened of opens.splice(0)) await mcp.close(opened);
});

const TOOLS = [
  { name: 'get_issue', description: 'Get one issue', inputSchema: { type: 'object', properties: { issue_key: { type: 'string' }, cloudId: { type: 'string' }, standIn: { type: 'object' } }, required: ['issue_key'] } },
  { name: 'free', description: 'No properties', inputSchema: { type: 'object' } },
  { name: 'twice', inputSchema: { type: 'object' } },
  { name: 'twice', inputSchema: { type: 'object' } },
];

// The command of a stand-in server with options, given in a file of their own.
const optionFiles = fs.realpathSync(tempDir('ks-mcp-options-'));
let optionCount = 0;
function standIn(options) {
  optionCount += 1;
  const file = path.join(optionFiles, `${optionCount}.json`);
  fs.writeFileSync(file, JSON.stringify({ tools: TOOLS, ...options }));
  return [process.execPath, STAND_IN, `@${file}`];
}
// What the system adds to the environment of every program it starts, whatever the parent gives: macOS adds its text
// encoding, and a run with coverage adds the coverage folder.
const SYSTEM_ADDED = ['__CF_USER_TEXT_ENCODING', 'NODE_V8_COVERAGE'];
const withoutSystem = (env) => Object.fromEntries(Object.entries(env).filter(([name]) => !SYSTEM_ADDED.includes(name)));
const readRecord = (file) => fs.readFileSync(file, 'utf8').trim().split('\n').map((line) => JSON.parse(line));

function validated(entry) {
  return validateInventory({ mcp: [{ name: 'jira', allow: ['get_issue'], ...entry }] }).mcp[0];
}

// A state folder and the environment of start for one open; KSPROXY_STATE_DIR keeps every folder in the test's own.
function place() {
  const base = fs.realpathSync(tempDir('ks-mcp-'));
  const home = path.join(base, 'home');
  fs.mkdirSync(home);
  return {
    base,
    env: {
      PATH: '/usr/bin:/bin', HOME: home, LANG: 'C', TMPDIR: base, KSPROXY_STATE_DIR: path.join(base, 'st'), OTHER_VARIABLE: 'never',
    },
  };
}

// said holds every line that the open says, also later through the live object; outputs the ones it marks as the
// output of the server ({ output: true }), which the table of start cuts at the width.
async function openWith(target, { env, secrets = {}, signal = new AbortController().signal } = {}) {
  const said = [];
  const outputs = [];
  const result = await mcp.open(target, {
    env: env ?? place().env,
    secrets,
    signal,
    say: (text, how) => {
      said.push(text);
      if (how?.output === true) outputs.push(text);
    },
  });
  const opened = result.ok ? { kind: 'mcp', target, ...result.extras } : null;
  if (opened !== null) opens.push(opened);
  return {
    result, said, outputs, opened,
  };
}

test('the kind meets the contract: no flag, the word mcp, and a tool that is never listed but answers', async () => {
  assert.equal(kindByKey('mcp'), mcp);
  assert.equal(KINDS.at(-1), mcp);
  assert.equal(mcp.flag, undefined);
  assert.deepEqual([mcp.key, mcp.label, mcp.word, mcp.noun, mcp.countNoun], ['mcp', 'mcp', 'mcp', 'MCP server', 'MCP server(s)']);
  assert.doesNotThrow(() => checkKind(mcp, KINDS));
  assert.equal(kindByCliName('mcp'), mcp);
  assert.equal(kindByTool('mcp_call'), mcp);
  const names = (inventory) => toolDefinitions(inventory).map((tool) => tool.name);
  assert.ok(!names({ mcp: [validated({ command: standIn({}) })] }).includes('mcp_call'));
  assert.ok(!names(null).includes('mcp_call'));
  assert.ok(names(null).includes('kafka_exec'));
  const { env } = place();
  assert.deepEqual(await callTool('mcp_call', { target: 'jira', tool: 'x' }, env), {
    text: 'No active session. Ask the user to run `ksproxy start` in their terminal.', isError: true,
  });
});

test('validate: a local and a remote target, with their defaults', () => {
  assert.deepEqual(validated({ command: ['uvx', 'mcp-atlassian@0.24.8'], description: 'd' }), {
    kind: 'mcp', name: 'jira', description: 'd', allow: ['get_issue'], block: [], arguments: {}, timeoutSeconds: 60, command: ['uvx', 'mcp-atlassian@0.24.8'], env: {},
  });
  assert.deepEqual(validated({
    command: ['~/bin/server', '--x'], env: { A: 'b', T: { fromEnv: 'JIRA_TOKEN' } }, arguments: { cloudId: 'c1' }, timeoutSeconds: 600,
  }), {
    kind: 'mcp',
    name: 'jira',
    description: '',
    allow: ['get_issue'],
    block: [],
    arguments: { cloudId: 'c1' },
    timeoutSeconds: 600,
    command: [path.join(process.env.HOME, 'bin', 'server'), '--x'],
    env: { A: 'b', T: { fromEnv: 'JIRA_TOKEN' } },
  });
  assert.deepEqual(validated({ url: 'https://api.example.com/mcp/x/issues/readonly?tools=all' }), {
    kind: 'mcp', name: 'jira', description: '', allow: ['get_issue'], block: [], arguments: {}, timeoutSeconds: 60, url: 'https://api.example.com/mcp/x/issues/readonly?tools=all', login: 'none', tokenEnv: null, userEnv: null,
  });
  // A remote target keeps no pingTimeoutSeconds unless the entry sets it; the set value is kept as it is, from 1 to 60.
  assert.equal(Object.hasOwn(validated({ url: 'https://api.example.com/mcp' }), 'pingTimeoutSeconds'), false);
  assert.deepEqual([1, 25, 60].map((seconds) => validated({ url: 'https://api.example.com/mcp', pingTimeoutSeconds: seconds }).pingTimeoutSeconds), [1, 25, 60]);
  assert.deepEqual(validated({ url: 'http://127.0.0.1:8080/mcp', login: 'token', tokenEnv: 'GH_TOKEN' }).tokenEnv, 'GH_TOKEN');
  const basic = validated({
    url: 'http://localhost/mcp', login: 'basic', userEnv: 'JIRA_USER', tokenEnv: 'JIRA_TOKEN',
  });
  assert.deepEqual([basic.login, basic.userEnv, basic.tokenEnv], ['basic', 'JIRA_USER', 'JIRA_TOKEN']);
  // A browser login: no token variables, the scopes and the port as given, else null; the other logins have neither key.
  const oauth = validated({ url: 'https://mcp.example.com/mcp', login: 'oauth' });
  assert.deepEqual(oauth, {
    kind: 'mcp', name: 'jira', description: '', allow: oauth.allow, block: [], arguments: {}, timeoutSeconds: 60,
    url: 'https://mcp.example.com/mcp', login: 'oauth', tokenEnv: null, userEnv: null, scopes: null, callbackPort: null,
  });
  const scoped = validated({
    url: 'https://mcp.example.com/mcp', login: 'oauth', scopes: ['user:read', 'dns.read', 'a'.repeat(128)], callbackPort: 8765,
  });
  assert.deepEqual([scoped.scopes, scoped.callbackPort], [['user:read', 'dns.read', 'a'.repeat(128)], 8765]);
  assert.deepEqual(validated({ url: 'https://mcp.example.com/mcp', login: 'oauth', scopes: Array.from({ length: 64 }, (_, i) => `s${i}`), callbackPort: 1024 }).callbackPort, 1024);
  assert.equal(validated({ url: 'https://mcp.example.com/mcp', login: 'oauth', callbackPort: 65535 }).callbackPort, 65535);
  assert.equal(Object.hasOwn(basic, 'scopes') || Object.hasOwn(basic, 'callbackPort'), false);
  assert.equal(validated({ url: 'http://[::1]:9/mcp' }).url, 'http://[::1]:9/mcp');
  const proto = validated({ command: ['server'], env: JSON.parse('{"__proto__": "x"}') });
  assert.ok(Object.hasOwn(proto.env, '__proto__'));
});

test('validate: every inventory error', () => {
  const refused = (entry, text) => assert.throws(
    () => validateInventory({ mcp: [{ name: 'jira', ...entry }] }),
    (err) => err instanceof InventoryError && err.message === `${W}: ${text}`,
    `${text} for ${JSON.stringify(entry)}`,
  );
  const words = 'command: must be a list of 1 to 50 words, the program and its arguments, each at most 1024 bytes and without control characters';
  refused({ command: ['x'], nope: 1 }, 'unknown key "nope"');
  refused({ command: ['x'], review: { reviewer: 'r' } }, 'review: is not supported for mcp targets in this version');
  refused({}, 'give exactly one of command (a local MCP server) and url (a remote one)');
  refused({ command: ['x'], url: 'https://example.com' }, 'give exactly one of command (a local MCP server) and url (a remote one)');
  refused({ command: ['x'], allow: 'any' }, 'allow: "any" is not supported for mcp targets; list the tools');
  refused({ command: ['x'], arguments: { 'a b': 1 } }, 'arguments: "a b" must be an argument name of letters, digits and _ . - (at most 64 characters)');
  refused({ command: ['x'], timeoutSeconds: 0 }, 'timeoutSeconds: must be an integer from 1 to 600');
  refused({ command: ['x'], timeoutSeconds: 601 }, 'timeoutSeconds: must be an integer from 1 to 600');
  for (const bad of [[], 'uvx', [1], Array(51).fill('x'), ['x', 'a\nb'], ['x', 'y'.repeat(1025)]]) refused({ command: bad }, words);
  refused({ command: ['relative/x'] }, 'command[0]: program: must be an absolute path, a path that starts with "~/", or a program name of letters, digits and _ . + - that is looked up on PATH');
  refused({ command: ['npx', 'server'] }, 'command: npx runs server without an exact version; write the package as name@1.2.3 or @scope/name@1.2.3');
  refused({ command: ['/usr/local/bin/uvx', 'mcp-atlassian'] }, 'command: uvx runs mcp-atlassian without an exact version; write name@1.2.3, or --from \'name==1.2.3\' and the command');
  for (const bad of [0, 61, 1.5, '10', null]) refused({ url: 'https://example.com/mcp', pingTimeoutSeconds: bad }, 'pingTimeoutSeconds: must be an integer from 1 to 60');
  for (const key of ['login', 'tokenEnv', 'userEnv', 'scopes', 'callbackPort', 'pingTimeoutSeconds']) refused({ command: ['x'], [key]: 'X' }, `${key}: is only for a remote MCP server (url)`);
  refused({ command: ['x'], env: [] }, 'env: must be an object of at most 50 variables, each a text or { "from": "secret", "key": NAME }');
  refused({ command: ['x'], env: Object.fromEntries(Array.from({ length: 51 }, (_, i) => [`V${i}`, 'x'])) }, 'env: must be an object of at most 50 variables, each a text or { "from": "secret", "key": NAME }');
  refused({ command: ['x'], env: { '1A': 'x' } }, 'env["1A"]: must be the name of an environment variable: letters, digits and "_", not starting with a digit');
  refused({ command: ['x'], env: { 'A-B': 'x' } }, 'env["A-B"]: must be the name of an environment variable: letters, digits and "_", not starting with a digit');
  refused({ command: ['x'], env: { LD_PRELOAD: 'x' } }, 'env["LD_PRELOAD"]: LD_PRELOAD changes how programs are loaded; name another variable');
  refused({ command: ['x'], env: { DYLD_INSERT_LIBRARIES: 'x' } }, 'env["DYLD_INSERT_LIBRARIES"]: DYLD_INSERT_LIBRARIES changes how programs are loaded; name another variable');
  refused({ command: ['x'], env: { A: 'x\ny' } }, 'env["A"]: a text value is at most 4096 bytes, without control characters');
  refused({ command: ['x'], env: { A: 'x'.repeat(4097) } }, 'env["A"]: a text value is at most 4096 bytes, without control characters');
  for (const bad of [1, null, {}, { fromEnv: 'A', more: 1 }]) refused({ command: ['x'], env: { A: bad } }, 'env["A"]: must be a text or { "from": "secret", "key": NAME }');
  refused({ command: ['x'], env: { A: { from: 'A' } } }, 'env["A"]: from: must be "secret", "env", "file" or "bash"');
  refused({ command: ['x'], env: { A: { fromEnv: 'PATH' } } }, 'env["A"].fromEnv: PATH is a variable the session needs; name a variable that must hold only the secret');
  refused({ command: ['x'], env: { A: { fromEnv: 'lower' } } }, 'env["A"].fromEnv: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_');
  refused({ url: 'https://example.com', env: {} }, 'env: is only for a local MCP server (command)');
  for (const bad of ['not a url', 42, '']) refused({ url: bad }, 'url: must be a URL');
  // TLS is the owner's choice: plain http to another host is accepted (start and check warn of it).
  for (const good of ['http://example.com/mcp', 'http://192.0.2.1/mcp', 'http://web1.example.com:8080/mcp?tools=all']) assert.equal(validated({ url: good }).url, good);
  for (const bad of ['ftp://example.com', 'ws://example.com/mcp', 'file:///tmp/mcp']) refused({ url: bad }, 'url: must use http or https');
  for (const bad of ['https://u:p@example.com/mcp', 'https://u@example.com/mcp', 'https://example.com/mcp#x']) refused({ url: bad }, 'url: must not contain a user name, a password or a fragment');
  const url = 'https://api.example.com/mcp';
  refused({ url, login: 'password' }, 'login: must be "none", "token", "basic" or "oauth"');
  // The browser login: its own fields, and the fields of the other logins that it does not use.
  for (const key of ['tokenEnv', 'userEnv']) refused({ url, login: 'oauth', [key]: 'SHOP_VAR' }, `${key}: is not used with login "oauth"`);
  const scopesText = 'scopes: must be a list of 1 to 64 scope names, each 1 to 128 characters without spaces, double quotes or backslashes';
  for (const bad of [[], Array.from({ length: 65 }, (_, i) => `s${i}`), [''], ['a b'], ['a"b'], ['a\\b'], ['a\x7fb'], ['é'], ['x'.repeat(129)], 'x', [1], null, ['user:read', 'a\tb']]) {
    refused({ url, login: 'oauth', scopes: bad }, scopesText);
  }
  for (const bad of [80, 1023, 65536, '8765', 1.5, null]) refused({ url, login: 'oauth', callbackPort: bad }, 'callbackPort: must be an integer from 1024 to 65535');
  // Two mistakes at once: the first check of the order names it.
  refused({ url, login: 'oauth', tokenEnv: 'X_VAR', scopes: [] }, 'tokenEnv: is not used with login "oauth"');
  refused({ url, login: 'oauth', scopes: [], callbackPort: 80 }, scopesText);
  for (const key of ['scopes', 'callbackPort']) {
    const value = key === 'scopes' ? ['user:read'] : 8765;
    refused({ url, [key]: value }, `${key}: goes only with login "oauth"`);
    refused({ url, login: 'token', tokenEnv: 'GH_TOKEN', [key]: value }, `${key}: goes only with login "oauth"`);
    refused({ url, login: 'basic', userEnv: 'U_VAR', tokenEnv: 'GH_TOKEN', [key]: value }, `${key}: goes only with login "oauth"`);
  }
  refused({ url, login: 'token' }, 'login "token" needs credentials.token');
  refused({ url, login: 'basic', userEnv: 'U_VAR' }, 'login "basic" needs credentials.token');
  refused({ url, tokenEnv: 'GH_TOKEN' }, 'tokenEnv needs login "token" or "basic"');
  refused({ url, login: 'token', tokenEnv: 'GH_TOKEN', userEnv: 'U_VAR' }, 'userEnv goes with login "basic", and login "basic" needs it');
  refused({ url, login: 'basic', tokenEnv: 'GH_TOKEN' }, 'userEnv goes with login "basic", and login "basic" needs it');
  refused({ url, login: 'token', tokenEnv: 'HOME' }, 'tokenEnv: HOME is a variable the session needs; name a variable that must hold only the token');
  refused({ url, login: 'basic', tokenEnv: 'T_VAR', userEnv: 'KSPROXY_X' }, 'userEnv: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_');
});

test('the names, the secrets, their hidden forms, the warnings and the agent notes of a target', () => {
  const local = validated({
    command: ['/usr/local/bin/uvx', 'mcp-atlassian@0.24.8'],
    env: {
      JIRA_URL: 'https://jira.example.com', JIRA_API_TOKEN: { fromEnv: 'JIRA_TOKEN' }, OTHER_TOKEN: { fromEnv: 'JIRA_TOKEN' }, PLAIN_KEY: 'k',
    },
    description: 'Jira',
    allow: ['get_issue', { tool: 'add', arguments: { k: 'regex((a+)+)' } }],
  });
  assert.equal(mcp.openingMessage(local), 'uvx mcp-atlassian@0.24.8, 4 variables');
  assert.equal(mcp.openingMessage({ ...local, env: { A: 'b' } }), 'uvx mcp-atlassian@0.24.8, 1 variable');
  assert.deepEqual(mcp.secrets(local), { env: ['JIRA_TOKEN'], files: [] });
  assert.deepEqual(mcp.hiddenForms(local, { JIRA_TOKEN: 'a"b\\c' }), ['a\\"b\\\\c']);
  assert.deepEqual(mcp.hiddenForms(local, { JIRA_TOKEN: 'plain-value' }), []);
  // A value with a line end or spaces at its ends is also hidden without them, as a server that trims it shows it.
  assert.deepEqual(mcp.hiddenForms(local, { JIRA_TOKEN: 'shop-token-0123456789\n' }), [
    'shop-token-0123456789', 'shop-token-0123456789\\n', 'shop-token-0123456789%0A', 'shop-token-0123456789%0a',
  ]);
  assert.deepEqual(mcp.hiddenForms(local, { JIRA_TOKEN: '  a"b  ', OTHER: 'tok-123456' }), ['a"b', '  a\\"b  ', 'a\\"b']);
  assert.deepEqual(mcp.hiddenForms(local, { JIRA_TOKEN: ' \n' }), [' \\n']);
  // A server that trims its token and names it, in a result and in an error, shows it hidden (answerOf, then the core).
  const trimmedHidden = ['shop-token-0123456789\n', ...mcp.hiddenForms(local, { JIRA_TOKEN: 'shop-token-0123456789\n' })];
  const at = { maxBytes: 100000, seconds: 5, hidden: trimmedHidden };
  const said = answerOf({ result: { content: [{ type: 'text', text: 'using token shop-token-0123456789' }] } }, at).stdout;
  assert.equal(hideSecrets(said, trimmedHidden), 'using token [hidden]');
  assert.equal(answerOf({ rpcError: { code: -1, message: 'token shop-token-0123456789 was refused by web1.example.com' } }, at).stderr,
    'the MCP server answered with an error: token [hidden] was refused by web1.example.com');
  assert.deepEqual(mcp.ruleWarnings(local), [
    'allow[1].arguments.k: this pattern can be very slow on some inputs',
    'env.PLAIN_KEY: holds a plain text, but its name looks like a secret; write { "from": "secret", "key": NAME } so that start holds it and hides it',
  ]);

  const remote = validated({
    url: 'https://api.example.com/mcp/x/issues?tools=all', login: 'basic', userEnv: 'JIRA_USER', tokenEnv: 'JIRA_TOKEN', description: 'GitHub',
  });
  assert.equal(mcp.openingMessage(remote), 'https://api.example.com/mcp/x/issues, basic auth from JIRA_USER and JIRA_TOKEN');
  assert.equal(mcp.openingMessage({ ...remote, login: 'token' }), 'https://api.example.com/mcp/x/issues, token from JIRA_TOKEN');
  assert.equal(mcp.openingMessage({ ...remote, login: 'none' }), 'https://api.example.com/mcp/x/issues, no login');
  assert.deepEqual(mcp.secrets(remote), { env: ['JIRA_USER', 'JIRA_TOKEN'], files: [], users: ['JIRA_USER'] });
  assert.deepEqual(mcp.secrets({ ...remote, login: 'token', userEnv: null }), { env: ['JIRA_TOKEN'], files: [] });
  assert.deepEqual(mcp.secrets({ ...remote, login: 'none', tokenEnv: null, userEnv: null }), { env: [], files: [] });
  assert.deepEqual(mcp.hiddenForms(remote, { JIRA_USER: 'someone', JIRA_TOKEN: 'tok-123456' }), [Buffer.from('someone:tok-123456').toString('base64')]);
  assert.deepEqual(mcp.ruleWarnings(remote), []);

  // A browser login: no token variables, and the record holds the login and its scopes, nothing of the login itself.
  const browser = validated({ url: 'https://mcp.example.com/mcp', login: 'oauth', scopes: ['user:read'], callbackPort: 8765 });
  assert.equal(mcp.openingMessage(browser), 'https://mcp.example.com/mcp, browser login');
  assert.deepEqual(mcp.secrets(browser), { env: [], files: [] });
  const waited = validated({ url: 'https://mcp.example.com/mcp', login: 'oauth', pingTimeoutSeconds: 5 });
  assert.equal(mcp.record({ target: waited, live: { toolNames: [] } }).pingTimeoutSeconds, 5);
  assert.deepEqual(mcp.record({ target: browser, live: { toolNames: [] } }), {
    kind: 'mcp',
    name: 'jira',
    description: '',
    allow: ['get_issue'],
    url: 'https://mcp.example.com/mcp',
    login: 'oauth',
    scopes: ['user:read'],
    arguments: {},
    timeoutSeconds: 60,
    tools: [],
    state: 'up',
  });

  const recorded = {
    ...mcp.record({ target: local, live: { toolNames: ['get_issue'] } }), arguments: { cloudId: 'c1' },
  };
  assert.deepEqual(mcp.record({ target: remote, live: { toolNames: [] } }), {
    kind: 'mcp',
    name: 'jira',
    description: 'GitHub',
    allow: ['get_issue'],
    url: 'https://api.example.com/mcp/x/issues',
    login: 'basic',
    tokenEnv: 'JIRA_TOKEN',
    userEnv: 'JIRA_USER',
    arguments: {},
    timeoutSeconds: 60,
    tools: [],
    state: 'up',
  });
  assert.equal(mcp.agentSection(recorded), [
    '### MCP server `jira` - Jira',
    '',
    '- Its allowed tools are in your tool list as `jira__TOOL`: `jira__get_issue`. Call them as you would call the server itself.',
    '- Allowed tools: get_issue; add {"k":"regex((a+)+)"}',
    '- The user fixed these arguments, which ksproxy adds to every call: `cloudId`. Leave them out.',
    '- A rule on an argument that holds a query (JQL, CQL or a search text) does not limit what the query reads: the user\'s account limits the data.',
    '- Answers are text: an image or a binary part is named, not shown. A call stops after 60 seconds.',
  ].join('\n'));
  assert.equal(mcp.agentSection({ ...recorded, description: '', tools: [], arguments: {} }), [
    '### MCP server `jira`',
    '',
    '- No tool of this server is in your tool list.',
    '- Allowed tools: get_issue; add {"k":"regex((a+)+)"}',
    '- A rule on an argument that holds a query (JQL, CQL or a search text) does not limit what the query reads: the user\'s account limits the data.',
    '- Answers are text: an image or a binary part is named, not shown. A call stops after 60 seconds.',
  ].join('\n'));
  assert.ok(mcp.toolBullet.includes('mcp_call'));
});

test('checkInput, auditedDetail and detailText: the call of ksproxy check, and what the audit keeps', () => {
  assert.deepEqual(mcp.checkInput(['get_issue']), { tool: 'get_issue' });
  assert.deepEqual(mcp.checkInput(['get_issue', '{"issue_key":', '"SHOP-1"}']), { tool: 'get_issue', arguments: { issue_key: 'SHOP-1' } });
  assert.deepEqual(mcp.checkInput(['get_issue', 'not', 'json']), { tool: 'get_issue', arguments: 'not json' });
  const { auditedDetail, detailText } = mcp.tool;
  const many = Object.fromEntries(Array.from({ length: 60 }, (_, i) => [`a${i}`, i]));
  const audited = auditedDetail({ tool: 't'.repeat(200), arguments: { long: 'x'.repeat(600), [`k${'y'.repeat(70)}`]: 1, obj: { b: 1, a: [true] }, ...many } });
  assert.equal(audited.tool.length, 128);
  assert.equal(audited.arguments.long.length, 500);
  assert.equal(audited.arguments.obj, '{"a":[true],"b":1}');
  assert.equal(audited.arguments[`k${'y'.repeat(62)}…`], '1');
  assert.equal(Object.keys(audited.arguments).length, 50);
  assert.deepEqual(auditedDetail({ tool: 3, arguments: 'x' }), { tool: null, arguments: null });
  assert.equal(detailText({ tool: 'get_issue', arguments: { b: 2, a: 'x' } }), 'get_issue {"a":"x","b":2}');
  assert.equal(detailText({ tool: 'get_issue', arguments: {} }), 'get_issue');
  assert.equal(detailText({ tool: 'get_issue', arguments: null }), 'get_issue');
  assert.equal(detailText({}), '(invalid)');
});

test('open: the exact environment and the empty private folder of a local server; close removes the folder', async () => {
  const { base, env } = place();
  const record = path.join(base, 'record.jsonl');
  const target = validated({
    command: standIn({ record }),
    env: { JIRA_URL: 'https://jira.example.com', JIRA_API_TOKEN: { fromEnv: 'JIRA_TOKEN' }, NODE_EXTRA_CA_CERTS: '/etc/ca.pem' },
  });
  const startEnv = {
    ...env, XDG_CACHE_HOME: '/c/xdg', UV_CACHE_DIR: '/c/uv', npm_config_cache: '/c/npm', LC_ALL: 'C',
  };
  const { result, said, opened } = await openWith(target, { env: startEnv, secrets: { JIRA_TOKEN: SECRET } });
  assert.equal(result.ok, true);
  // The count goes on the UP line of the core; the open says nothing.
  assert.deepEqual(said, []);
  assert.equal(mcp.count(target, opened), '1 of 4 tools');
  assert.deepEqual(result.notes, []);
  const [started] = readRecord(record);
  assert.deepEqual(withoutSystem(started.env), {
    PATH: '/usr/bin:/bin',
    HOME: env.HOME,
    LANG: 'C',
    LC_ALL: 'C',
    TMPDIR: base,
    XDG_CACHE_HOME: '/c/xdg',
    UV_CACHE_DIR: '/c/uv',
    npm_config_cache: '/c/npm',
    JIRA_URL: 'https://jira.example.com',
    JIRA_API_TOKEN: SECRET,
    NODE_EXTRA_CA_CERTS: '/etc/ca.pem',
  });
  assert.equal(path.dirname(started.cwd), path.join(base, 'st', 'run'));
  assert.match(path.basename(started.cwd), /^mcp-/);
  assert.deepEqual(fs.readdirSync(started.cwd), []);
  assert.equal(fs.statSync(started.cwd).mode & 0o777, 0o700);
  assert.deepEqual(serverEnv(target, { HOME: '/h' }, { JIRA_TOKEN: 't' }), {
    HOME: '/h', JIRA_URL: 'https://jira.example.com', JIRA_API_TOKEN: 't', NODE_EXTRA_CA_CERTS: '/etc/ca.pem',
  });
  await mcp.close(opened);
  assert.equal(fs.existsSync(started.cwd), false);
  // A folder that cannot be removed is left to the next start; close never throws.
  await mcp.close({ live: { client: { close: async () => {} }, cwd: 'a\u0000b' } });
  assert.deepEqual(said, [], 'a server that ends at close says nothing');
  assert.equal(mcp.downMessage(target, 'down', opened), 'the MCP server stopped (exit 0)');
});

test('open: a program that cannot be found or a private folder that cannot be made skips the target', async () => {
  const { base, env } = place();
  assert.deepEqual((await openWith(validated({ command: ['no-such-mcp-server'] }), { env })).result, {
    ok: false, error: 'program no-such-mcp-server was not found on PATH',
  });
  fs.mkdirSync(env.KSPROXY_STATE_DIR);
  fs.writeFileSync(path.join(env.KSPROXY_STATE_DIR, 'run'), 'a file');
  const { result, said } = await openWith(validated({ command: standIn({}) }), { env });
  assert.deepEqual(result, { ok: false, error: 'could not make the private folder of the MCP server' });
  assert.deepEqual(said, []);
  // An open that throws skips the target and never reaches start.
  assert.deepEqual(await mcp.open(validated({ command: standIn({}) }), { env, secrets: null }), {
    ok: false, error: 'the MCP server failed; its last lines are in the start terminal',
  });
  assert.ok(base);
});

test('open: a server that fails says why and its last stderr lines, every secret hidden; the SKIPPED text is fixed', async () => {
  const { env } = place();
  const lines = Array.from({ length: 30 }, (_, i) => `line ${i} @SECRET@`).join('\n');
  const target = validated({
    command: standIn({ secretVar: 'TOKEN_OF_TEST', stderrText: `${lines}\nlast ${'z'.repeat(700)}\n`, exitAt: 1 }),
    env: { TOKEN_OF_TEST: { fromEnv: 'JIRA_TOKEN' } },
  });
  const { result, said, outputs } = await openWith(target, { env, secrets: { JIRA_TOKEN: SECRET } });
  assert.deepEqual(result, { ok: false, error: 'the MCP server failed; its last lines are in the start terminal' });
  assert.equal(said[0], 'the MCP server failed: the MCP server stopped (exit 3)');
  assert.equal(said.length, 21);
  // The stderr lines repeat the output of the server, and are marked so; the reason is not.
  assert.deepEqual(outputs, said.slice(1));
  assert.equal(said[1], 'stderr: line 11 [hidden]');
  assert.equal(said[20], `stderr: last ${'z'.repeat(494)}…`);
  assert.ok(!said.join('\n').includes(SECRET));
  assert.equal(fs.readdirSync(path.join(env.KSPROXY_STATE_DIR, 'run')).length, 0);

  // tools/list refused with the secret in its message: hidden in the said line.
  const listing = validated({
    command: standIn({ secretVar: 'TOKEN_OF_TEST', listAnswer: { error: { code: -32000, message: 'no list for @SECRET@' } } }),
    env: { TOKEN_OF_TEST: { fromEnv: 'JIRA_TOKEN' } },
  });
  const refused = await openWith(listing, { env, secrets: { JIRA_TOKEN: SECRET } });
  assert.deepEqual(refused.result, { ok: false, error: 'the MCP server failed; its last lines are in the start terminal' });
  assert.deepEqual(refused.said, ['the MCP server failed: the MCP server refused tools/list: no list for [hidden]']);

  // A secret that spans two lines, such as a key, is hidden whole in the stderr lines.
  const multiLine = 'line-one-of-shop-key\nline-two-of-shop-key';
  const key = validated({
    command: standIn({ secretVar: 'TOKEN_OF_TEST', stderrText: 'bad key: @SECRET@\n', exitAt: 1 }),
    env: { TOKEN_OF_TEST: { fromEnv: 'JIRA_TOKEN' } },
  });
  const keyed = await openWith(key, { env, secrets: { JIRA_TOKEN: multiLine } });
  assert.deepEqual(keyed.said, ['the MCP server failed: the MCP server stopped (exit 3)', 'stderr: bad key: [hidden]']);
});

test('open: the limit covers the start and tools/list, and a stop ends the wait without saying more', async () => {
  const { env } = place();
  limits.startMs = 1500;
  const slow = await openWith(validated({ command: standIn({ slowListMs: 60000 }) }), { env });
  assert.deepEqual(slow.result, { ok: false, error: 'the MCP server failed; its last lines are in the start terminal' });
  assert.deepEqual(slow.said, ['the MCP server failed: the wait for tools/list was stopped']);
  const never = await openWith(validated({ command: standIn({ slowStartMs: 60000 }) }), { env });
  assert.deepEqual(never.said, ['the MCP server failed: the MCP server was not ready within 1.5 seconds']);

  limits.startMs = 120000;
  for (const options of [{ slowStartMs: 60000 }, { slowListMs: 60000 }]) {
    const stop = new AbortController();
    const pending = openWith(validated({ command: standIn(options) }), { env, signal: stop.signal });
    setTimeout(() => stop.abort(), 300);
    const stopped = await pending;
    assert.deepEqual(stopped.result, { ok: false, error: 'the start of the MCP server was stopped' });
    assert.deepEqual(stopped.said, []);
  }
});

test('open: the notes name a rule the server does not match, and more than MAX_TOOLS tools', async () => {
  const { env } = place();
  const target = validated({
    command: standIn({ tools: 2001, pageSize: 1000 }),
    allow: ['tool_1', { tool: 'tool_2', arguments: { other: '*' } }, 'missing'],
  });
  const { result, said, opened } = await openWith(target, { env });
  assert.deepEqual(result.notes, [
    'the MCP server lists more than 2000 tools; only the first 2000 were read',
    'allow[1]: the tool tool_2 declares no argument other',
    'allow[2]: the MCP server does not list the tool missing',
  ]);
  assert.deepEqual(said, []);
  assert.equal(mcp.count(target, opened), '2 of 2000 tools');
  await mcp.close(opened);
});

test('perform: pinned arguments the tool declares are added, an undeclared argument is refused, then the call', async () => {
  const { base, env } = place();
  const record = path.join(base, 'record.jsonl');
  const target = validated({
    command: standIn({ record }), allow: ['get_issue', 'free', 'twice', 'gone'], arguments: { cloudId: 'c1', site: 's1' }, timeoutSeconds: 2,
  });
  const { opened } = await openWith(target, { env });
  const perform = (input, timeoutMs = 60000) => mcp.perform(target, { allowed: true }, {
    timeoutMs, maxBytes: 1000, signal: new AbortController().signal, input, opened,
  });
  assert.deepEqual(await perform({ tool: 'get_issue', arguments: { issue_key: 'SHOP-1' } }), {
    exitCode: 0, stdout: 'called get_issue with {"issue_key":"SHOP-1","cloudId":"c1"}', stderr: '', truncated: false,
  });
  // A server argument named timeout_seconds is the server's own: ksproxy neither takes nor drops it.
  assert.deepEqual(await perform({ tool: 'free', arguments: { any: 1, timeout_seconds: 5 } }), {
    exitCode: 0, stdout: 'called free with {"any":1,"timeout_seconds":5,"cloudId":"c1","site":"s1"}', stderr: '', truncated: false,
  });
  assert.deepEqual(await perform({ tool: 'get_issue', arguments: { issue_key: 'SHOP-1', other: 1 } }), {
    exitCode: 1, stdout: '', stderr: 'the tool get_issue declares no argument "other"; the call was not sent',
  });
  assert.deepEqual(await perform({ tool: 'twice' }), {
    exitCode: 1, stdout: '', stderr: 'the MCP server lists the tool twice more than once; the call was not sent',
  });
  assert.deepEqual(await perform({ tool: 'gone' }), {
    exitCode: 1, stdout: '', stderr: 'the MCP server did not list the tool gone when the target opened; the call was not sent',
  });
  const calls = readRecord(record).filter((entry) => entry.got?.method === 'tools/call').map((entry) => entry.got.params.name);
  assert.deepEqual(calls, ['get_issue', 'free']);
  // The time limit is the smaller of the call's and the target's timeoutSeconds.
  const slowTarget = validated({ command: standIn({ slowCallMs: 10000 }), timeoutSeconds: 2 });
  const slow = await openWith(slowTarget, { env });
  const late = (timeoutMs) => mcp.perform(slowTarget, {}, {
    timeoutMs, maxBytes: 1000, signal: new AbortController().signal, input: { tool: 'free' }, opened: slow.opened,
  });
  assert.deepEqual(await late(60000), {
    exitCode: null, stdout: '', stderr: 'the MCP server did not answer within 2 seconds', timedOut: true, ownStderr: true,
  });
  assert.deepEqual(await late(1000), {
    exitCode: null, stdout: '', stderr: 'the MCP server did not answer within 1 seconds', timedOut: true, ownStderr: true,
  });
});

test('perform: the block list is checked again on the arguments that are really sent', async () => {
  const { base, env } = place();
  const record = path.join(base, 'record.jsonl');
  const tools = [
    { name: 'delete_issue', inputSchema: { type: 'object', properties: { issue_key: { type: 'string' } } } },
    { name: 'create_issue', inputSchema: { type: 'object', properties: { issue_key: { type: 'string' }, project: { type: 'string' } } } },
  ];
  const target = validated({
    command: standIn({ tools, record }),
    arguments: { project: 'SANDBOX' },
    allow: ['delete_issue', 'create_issue'],
    block: [
      { tool: 'delete_issue', arguments: { project: 'PROD' } }, { tool: 'create_issue', arguments: { project: 'PROD' } },
      { tool: 'create_issue', arguments: { issue_key: 'HR-1' } },
    ],
  });
  const { opened } = await openWith(target, { env });
  // An argument sent as null counts as left out, in decide and in perform alike.
  const nullKey = { tool: 'create_issue', arguments: { issue_key: null } };
  const nullText = 'blocked for this target by the rule block[2]: create_issue {"issue_key":"HR-1"}';
  assert.deepEqual(mcp.decide(target, nullKey), {
    allowed: false, blocked: true, reason: nullText, short: 'blocked',
  });
  assert.deepEqual(await mcp.perform(target, { allowed: true }, {
    timeoutMs: 5000, maxBytes: 1000, signal: new AbortController().signal, input: nullKey, opened,
  }), { exitCode: 1, stdout: '', stderr: `${nullText}; the call was not sent` });
  const send = async (tool) => {
    const input = { tool, arguments: { issue_key: 'PROD-1' } };
    // decide sees the pinned project SANDBOX, which no block rule names, and allows the call.
    const decision = mcp.decide(target, input);
    assert.deepEqual(decision, { allowed: true, rule: tool });
    return mcp.perform(target, decision, {
      timeoutMs: 5000, maxBytes: 1000, signal: new AbortController().signal, input, opened,
    });
  };
  // delete_issue does not declare project, so it is sent without it, and the server picks the project: the rule that
  // names project counts it as left out, and blocks.
  assert.deepEqual(await send('delete_issue'), {
    exitCode: 1, stdout: '', stderr: 'blocked for this target by the rule block[0]: delete_issue {"project":"PROD"}; the call was not sent',
  });
  assert.deepEqual(await send('create_issue'), {
    exitCode: 0, stdout: 'called create_issue with {"issue_key":"PROD-1","project":"SANDBOX"}', stderr: '', truncated: false,
  });
  // A call that reaches perform without decide, as no path of the core does, is still checked.
  assert.deepEqual(await mcp.perform(target, { allowed: true }, {
    timeoutMs: 5000, maxBytes: 1000, signal: new AbortController().signal, input: { tool: 'DELETE_ISSUE' }, opened,
  }), { exitCode: 1, stdout: '', stderr: 'the MCP server did not list the tool DELETE_ISSUE when the target opened; the call was not sent' });
  const calls = readRecord(record).filter((entry) => entry.got?.method === 'tools/call').map((entry) => entry.got.params.name);
  assert.deepEqual(calls, ['create_issue']);
});

test('perform: a call is sent only when a rule allows the arguments that are sent, without the pinned ones the tool does not declare', async () => {
  const { base, env } = place();
  const record = path.join(base, 'record.jsonl');
  const tools = [
    { name: 'delete_issue', inputSchema: { type: 'object', properties: { issue_key: { type: 'string' } } } },
    { name: 'create_issue', inputSchema: { type: 'object', properties: { issue_key: { type: 'string' }, project: { type: 'string' } } } },
    { name: 'close_issue', inputSchema: { type: 'object', properties: { issue_key: { type: 'string' } } } },
  ];
  const target = validated({
    command: standIn({ tools, record }),
    arguments: { project: 'SANDBOX' },
    allow: [{ tool: 'delete_issue', arguments: { project: 'SANDBOX' } }, { tool: 'create_issue', arguments: { project: 'SANDBOX' } }, 'close_issue'],
  });
  const { result, opened } = await openWith(target, { env });
  // The warning at start stays: the rule names an argument that the tool does not declare.
  assert.deepEqual(result.notes, ['allow[0]: the tool delete_issue declares no argument project']);
  const recorded = mcp.record(opened);
  const send = (tool) => {
    const input = { tool, arguments: { issue_key: 'PROD-1' } };
    const decision = mcp.decide(recorded, input);
    assert.equal(decision.allowed, true, tool);
    return mcp.perform(recorded, decision, {
      timeoutMs: 5000, maxBytes: 1000, signal: new AbortController().signal, input, opened,
    });
  };
  assert.deepEqual(await send('delete_issue'), {
    exitCode: 1, stdout: '', stderr: 'no rule allows delete_issue without the pinned arguments it does not declare (project), which ksproxy does not send; the call was not sent',
  });
  assert.deepEqual(await send('create_issue'), {
    exitCode: 0, stdout: 'called create_issue with {"issue_key":"PROD-1","project":"SANDBOX"}', stderr: '', truncated: false,
  });
  assert.deepEqual(await send('close_issue'), {
    exitCode: 0, stdout: 'called close_issue with {"issue_key":"PROD-1"}', stderr: '', truncated: false,
  });
  const calls = readRecord(record).filter((entry) => entry.got?.method === 'tools/call').map((entry) => entry.got.params.name);
  assert.deepEqual(calls, ['create_issue', 'close_issue']);
});

test('open: a server whose pages of tools/list pass maxListBytes in all is skipped, over stdio and HTTP', async () => {
  limits.maxListBytes = 2000;
  const said = ['the MCP server failed: the list of tools of the MCP server takes more than 2000 bytes over all its pages'];
  const local = await openWith(validated({ command: standIn({ tools: 40, pageSize: 1 }) }));
  assert.deepEqual(local.result, { ok: false, error: 'the MCP server failed; its last lines are in the start terminal' });
  assert.deepEqual(local.said, said);
  const server = await startHttpStandIn({ tools: 40, pageSize: 1 });
  try {
    const remote = await openWith(validated({ url: server.url }));
    assert.deepEqual(remote.result, { ok: false, error: 'the MCP server could not be reached; the reason is in the start terminal' });
    assert.deepEqual(remote.said, said);
  } finally {
    await server.close();
  }
});

test('ruleWarnings: a url query name or a command word that seems to hold a secret, named by field and index, never the value', () => {
  const query = (i) => `url.query[${i}]: its name looks like a secret; the log and session.json hold the origin and the path only, and answers hide its value when it has 8 characters or more, but the inventory file holds it as written; give the secret through login "token" or "basic" with credentials.token, which start holds and hides`;
  const remote = validated({ url: 'https://api.example.com/mcp?tools=all&api_KEY=v1&x=1&Token=v2&sig=v3&author=v4&passwd=v5&my_Secret=v6&password=v7' });
  assert.deepEqual(mcp.ruleWarnings(remote), [1, 3, 4, 5, 6, 7, 8].map(query));
  assert.deepEqual(mcp.ruleWarnings(validated({ url: 'https://api.example.com/mcp?tools=all' })), []);
  // Plain http to a host that is not this machine: one warning, after those of the rules and of the query.
  const plain = 'url: plain http: any credential, every request and every answer travel without TLS, and anyone on the way to the server can read them; use https when the server has it';
  assert.deepEqual(mcp.ruleWarnings(validated({ url: 'http://api.example.com/mcp' })), [plain]);
  assert.deepEqual(mcp.ruleWarnings(validated({ url: 'http://192.0.2.1:8080/mcp?api_key=v1', allow: [{ tool: 'add', arguments: { k: 'regex((a+)+)' } }] })), [
    'allow[0].arguments.k: this pattern can be very slow on some inputs', query(0), plain,
  ]);
  for (const quiet of ['https://192.0.2.1/mcp', 'http://localhost:8080/mcp', 'http://127.0.0.1:8080/mcp', 'http://[::1]:8080/mcp']) {
    assert.deepEqual(mcp.ruleWarnings(validated({ url: quiet })), [], quiet);
  }
  // A local server has no url, so no such warning.
  assert.ok(!mcp.ruleWarnings(validated({ command: ['server', 'http://web1.example.com/x'] })).some((w) => w.includes('plain http')));
  const userinfo = (i) => `command[${i}]: holds a URL with a user name and a password; the command is written whole to session.json and the log, so put the secret in env with { "from": "secret", "key": NAME }`;
  const option = (i) => `command[${i}]: looks like an option that gives a secret; the command is written whole to session.json and the log, so put the secret in env with { "from": "secret", "key": NAME }`;
  const command = [
    'server', '--jira-url', 'https://u:p@jira.example.com', '--Token', 'abc', '--api-key=xyz', '--APIKEY', '--password=pw1', '--secret',
    'git+https://user:pw2@example.com/r.git', '--jira-token', 'https://jira.example.com:443/x', 'https://user@example.com', '--read-only',
    '--url=token', 'postgres://db.example.com:5432/x', '-p', 'passwd', '--passwd',
  ];
  const warnings = mcp.ruleWarnings(validated({ command }));
  const text = (i) => `command[${i}]: holds a text that looks like a secret; the command is written whole to session.json and the log, so put the secret in env with { "from": "secret", "key": NAME }`;
  assert.deepEqual(warnings, [userinfo(2), option(3), option(5), option(6), option(7), option(8), userinfo(9), option(10), text(12), option(18)]);
  for (const value of ['abc', 'xyz', 'u:p', 'pw1', 'pw2', 'v1']) assert.ok(!warnings.join('\n').includes(value), value);
  assert.deepEqual(mcp.ruleWarnings(validated({ command: ['server', '--read-only'] })), []);
  // A variable set to a value, alone or as the value of an option, and a header that gives a secret.
  const setting = (i) => `command[${i}]: sets a variable whose name looks like a secret; the command is written whole to session.json and the log, so put the secret in env with { "from": "secret", "key": NAME }`;
  const header = (i) => `command[${i}]: looks like a header that gives a secret; the command is written whole to session.json and the log, so put the secret in env with { "from": "secret", "key": NAME }`;
  const words = [
    'my-server', '-e', 'GITHUB_PERSONAL_ACCESS_TOKEN=ghp_abc', '-e', 'GITHUB_TOOLSETS=issues', '--env=API_KEY=abc2', '-e', 'GH_TOKEN',
    '--header', 'Authorization: Bearer abc3', '-H', 'X-Api-Key: abc4', '--header=Authorization:Basic abc5',
    'Content-Type: application/json', 'TOKEN=',
  ];
  const told = mcp.ruleWarnings(validated({ command: words }));
  assert.deepEqual(told, [setting(2), setting(5), header(9), header(11), header(12)]);
  // The likeliest mistake with a pinned runner: docker run -e with the value written in.
  const docker = ['docker', 'run', '-i', '--rm', '-e', 'GITHUB_PERSONAL_ACCESS_TOKEN=ghp_abc', '-e', 'GH_TOKEN', 'img:1'];
  assert.deepEqual(mcp.ruleWarnings(validated({ command: docker })), [setting(5)]);
  for (const value of ['ghp_abc', 'abc2', 'abc3', 'abc4', 'abc5']) assert.ok(!told.join('\n').includes(value), value);  // A text for a scheme word and a long token, and an option with its value after "=", in a command word.
  const long = mcp.ruleWarnings(validated({ command: ['server', '--token=abcdefghijklmnop', '--password=supersecretvalue1', 'Authorization: Bearer abcdefghijklmnop'] }));
  assert.deepEqual(long.map((w) => w.split(':')[0]), ['command[1]', 'command[2]', 'command[3]']);
});

test('the sample of ksproxy init names a reserved host, never a site that may be real', () => {
  const [sample] = mcp.sample;
  assert.equal(sample.env.JIRA_URL, 'https://jira.example.com');
  assert.equal(sample.description, 'Jira of jira.example.com');
  assert.equal(validateInventory({ mcp: structuredClone(mcp.sample) }).mcp[0].env.JIRA_URL, 'https://jira.example.com');
});

test('onEnd: a server that stops makes the target down and says its last lines, hidden; probe and downMessage follow', async () => {
  const { env } = place();
  const target = validated({
    command: standIn({ secretVar: 'TOKEN_OF_TEST', stderrText: 'ready\n', exitAt: 4, exitCode: 7 }),
    env: { TOKEN_OF_TEST: { fromEnv: 'JIRA_TOKEN' } },
  });
  const { result, said, outputs, opened } = await openWith(target, { env, secrets: { JIRA_TOKEN: SECRET } });
  assert.equal(result.ok, true);
  assert.equal(await mcp.probe(target, { opened }), 'up');
  const answer = await mcp.perform(target, {}, {
    timeoutMs: 5000, maxBytes: 100, signal: new AbortController().signal, input: { tool: 'free' }, opened,
  });
  assert.deepEqual(answer, { exitCode: 1, stdout: '', stderr: 'the MCP server stopped (exit 7)' });
  await waitFor(() => said.length === 2, 5000, 'the said lines of the end');
  assert.deepEqual(said, ['the MCP server stopped (exit 7); the target is down', 'stderr: ready']);
  assert.deepEqual(outputs, ['stderr: ready']);
  assert.equal(await mcp.probe(target, { opened }), 'down');
  assert.equal(mcp.downMessage(target, 'down', opened), 'the MCP server stopped (exit 7)');
  assert.deepEqual(mcp.doctor(opened), { ok: true, detail: '4 tools listed, 1 exported; the credential is checked only by a call' });
  await mcp.close(opened);
  assert.equal(said.length, 2);
});

test('tailLines: secrets hidden again and each line clipped; the engine already dropped a cut secret from the whole text', () => {
  const hidden = ['ABCDEFGHIJKL'];
  assert.deepEqual(tailLines(['GHIJKL first', 'middle ABCDEFGHIJKL and GHIJ', 'last ABCD'], hidden), [
    'GHIJKL first', 'middle [hidden] and GHIJ', 'last ABCD',
  ]);
  assert.deepEqual(tailLines([], hidden), []);
  assert.deepEqual(tailLines(['x'.repeat(600)], []), [`${'x'.repeat(499)}…`]);
});

test('sessionFiles: none without an open target; the budget of a session shortens the exported list and says so', () => {
  assert.deepEqual(mcp.sessionFiles([]), []);
  const said = [];
  const big = (i) => ({ tool: `t${i}`, definition: { name: `a__t${i}`, description: 'd'.repeat(400 * 1024), inputSchema: { type: 'object' } } });
  const exported = [0, 1, 2].map(big);
  const live = { exported, toolNames: exported.map((item) => item.tool), say: (text) => said.push(text) };
  const recorded = mcp.record({ target: validated({ command: ['server'] }), live });
  const [file] = mcp.sessionFiles([{ target: { name: 'a', timeoutSeconds: 60 }, live }]);
  assert.equal(file.name, 'mcp-tools.json');
  const parsed = JSON.parse(file.text);
  assert.equal(parsed.pid, process.pid);
  assert.ok(Number.isFinite(parsed.processStartedAt));
  assert.deepEqual(parsed.tools.map((t) => t.tool), ['t0', 't1']);
  assert.deepEqual(recorded.tools, ['t0', 't1']);
  assert.deepEqual(said, ['1 more tools are not exported: the tools of a session take at most 1 MiB']);
});

// A client as connectHttp gives it, with what each test asks of it.
function fakeHttp(behaviour = {}) {
  const calls = [];
  const client = {
    era: '2026-07-28',
    serverInfo: { name: 'remote', version: '1' },
    listTools: async () => behaviour.list ?? { tools: TOOLS, capped: false },
    callTool: async (name, args, options) => {
      calls.push({ name, args, timeoutMs: options.timeoutMs });
      return behaviour.call ?? { result: { content: [{ type: 'text', text: `remote ${name}` }] }, truncated: false };
    },
    health: async () => {
      calls.push({ ping: true });
      return behaviour.health ?? { state: 'up', step: 'ping', status: null };
    },
    onEnd: () => {},
    close: async () => {
      calls.push({ closed: true });
      if (behaviour.closeFails) throw new Error('gone');
    },
  };
  const connect = async (options) => {
    calls.push({ connect: options });
    if (behaviour.connectFails) throw new Error(behaviour.connectFails);
    return client;
  };
  return { connect, calls, client };
}

test('url targets: the connect gets the URL, the token header and the limits; calls, HTTP errors, pings and close', async () => {
  const fake = fakeHttp();
  connectors.http = fake.connect;
  limits.pingEveryMs = 0;
  const target = validated({ url: 'https://api.example.com/mcp?tools=all', login: 'token', tokenEnv: 'GH_TOKEN' });
  const { result, said, opened } = await openWith(target, { secrets: { GH_TOKEN: SECRET } });
  assert.equal(result.ok, true);
  assert.deepEqual(said, []);
  assert.equal(mcp.count(target, opened), '1 of 4 tools');
  const { connect } = fake.calls[0];
  // headers is a function, as connectHttp takes it: the engine asks it for each request.
  assert.deepEqual({ ...connect, signal: connect.signal instanceof AbortSignal, headers: connect.headers() }, {
    url: 'https://api.example.com/mcp?tools=all',
    headers: { authorization: `Bearer ${SECRET}` },
    signal: true,
    limitMs: 30000,
    maxMessageBytes: 16 * 1024 * 1024,
    maxListBytes: 16 * 1024 * 1024,
    hidden: [SECRET],
  });
  const perform = (outcome) => {
    fake.client.callTool = async () => outcome;
    return mcp.perform(target, {}, {
      timeoutMs: 1000, maxBytes: 100, signal: new AbortController().signal, input: { tool: 'get_issue', arguments: { issue_key: 'A-1' } }, opened,
    });
  };
  assert.deepEqual(await perform({ result: { content: [{ type: 'text', text: 'remote' }] }, truncated: false }), {
    exitCode: 0, stdout: 'remote', stderr: '', truncated: false,
  });
  // The shapes only the HTTP transport gives: each a fixed text, never a body.
  for (const [outcome, stderr] of [
    [{ httpError: { status: 503, retryAfter: 30 } }, 'the MCP server answered HTTP 503, retry after 30 seconds'],
    [{ httpError: { status: 301, retryAfter: null } }, 'the MCP server answered HTTP 301'],
    [{ unreachable: true }, 'the MCP server could not be reached'],
    [{ unreachable: true, reason: 'the connection timed out' }, 'the MCP server could not be reached: the connection timed out'],
    [{ cutOff: true }, 'the answer of the MCP server was cut off'],
    [{ rpcError: { code: -32602, message: 'ksproxy cannot send this call: a value of Mcp-Param-Key holds a newline' } }, 'ksproxy cannot send this call: a value of Mcp-Param-Key holds a newline'],
  ]) {
    assert.deepEqual(await perform(outcome), { exitCode: 1, stdout: '', stderr });
  }
  assert.equal(await mcp.probe(target, { opened }), 'up');
  fake.client.health = async () => ({ state: 'down', step: 'ping', status: null });
  assert.equal(await mcp.probe(target, { opened }), 'down');
  assert.equal(mcp.downMessage(target, 'down', opened), 'the MCP server did not answer a ping');
  // The reason says what happened, as a fixed text, for each step.
  for (const [step, status, wanted] of [
    ['ping', null, 'the MCP server did not answer a ping'],
    ['server/discover', null, 'the MCP server did not answer server/discover'],
    ['ping', 404, 'the MCP server answered the ping with HTTP 404'],
    ['server/discover', 503, 'the MCP server answered server/discover with HTTP 503'],
  ]) {
    fake.client.health = async () => ({ state: 'down', step, status });
    limits.pingEveryMs = 0;
    assert.equal(await mcp.probe(target, { opened }), 'down');
    assert.equal(mcp.downMessage(target, 'down', opened), wanted);
  }
  limits.pingEveryMs = 300000;
  fake.client.health = async () => assert.fail('pinged within five minutes');
  assert.equal(await mcp.probe(target, { opened }), 'down');
  assert.deepEqual(mcp.doctor(opened), { ok: true, detail: '4 tools listed, 1 exported' });
  await mcp.close(opened);
  assert.deepEqual(fake.calls.at(-1), { closed: true });

  const basic = validated({
    url: 'https://api.example.com/mcp', login: 'basic', userEnv: 'JIRA_USER', tokenEnv: 'JIRA_TOKEN',
  });
  const other = fakeHttp({ closeFails: true });
  connectors.http = other.connect;
  const opened2 = (await openWith(basic, { secrets: { JIRA_USER: 'someone@example.com', JIRA_TOKEN: SECRET } })).opened;
  assert.deepEqual(other.calls[0].connect.headers(), { authorization: `Basic ${Buffer.from(`someone@example.com:${SECRET}`).toString('base64')}` });
  await mcp.close(opened2);
  const none = fakeHttp();
  connectors.http = none.connect;
  await openWith(validated({ url: 'https://api.example.com/mcp' }));
  assert.deepEqual(none.calls[0].connect.headers(), {});
});

test('url targets: the ping waits probeMs, or the pingTimeoutSeconds of the target, and the record shows only a set value', async (t) => {
  const waits = [];
  t.mock.method(AbortSignal, 'timeout', (ms) => {
    waits.push(ms);
    return new AbortController().signal;
  });
  limits.pingEveryMs = 0;
  try {
    for (const [extra, wanted] of [[{}, 10000], [{ pingTimeoutSeconds: 1 }, 1000], [{ pingTimeoutSeconds: 60 }, 60000]]) {
      connectors.http = fakeHttp().connect;
      const target = validated({ url: 'https://api.example.com/mcp', ...extra });
      const { opened } = await openWith(target);
      waits.length = 0;
      assert.equal(await mcp.probe(target, { opened }), 'up');
      assert.deepEqual(waits, [wanted]);
      assert.equal(Object.hasOwn(mcp.record(opened), 'pingTimeoutSeconds'), extra.pingTimeoutSeconds !== undefined);
      assert.equal(mcp.record(opened).pingTimeoutSeconds, extra.pingTimeoutSeconds);
      await mcp.close(opened);
    }
    // A test lowers probeMs: a target without the field follows it.
    limits.probeMs = 50;
    connectors.http = fakeHttp().connect;
    const plain = validated({ url: 'https://api.example.com/mcp' });
    const plainOpened = (await openWith(plain)).opened;
    waits.length = 0;
    await mcp.probe(plain, { opened: plainOpened });
    assert.deepEqual(waits, [50]);
    await mcp.close(plainOpened);
  } finally {
    limits.pingEveryMs = 300000;
    limits.probeMs = 10000;
  }
});

test('url targets: a secret that cannot go in a header, a failed connect and a failed list skip the target, hidden', async () => {
  connectors.http = fakeHttp().connect;
  const target = validated({ url: 'https://api.example.com/mcp', login: 'token', tokenEnv: 'GH_TOKEN' });
  assert.deepEqual((await openWith(target, { secrets: { GH_TOKEN: 'a\r\nb' } })).result, {
    ok: false, error: 'GH_TOKEN holds a character that is not allowed',
  });
  connectors.http = fakeHttp({ connectFails: `refused by ${SECRET}` }).connect;
  const failed = await openWith(target, { secrets: { GH_TOKEN: SECRET } });
  assert.deepEqual(failed.result, { ok: false, error: 'the MCP server could not be reached; the reason is in the start terminal' });
  assert.deepEqual(failed.said, ['the MCP server failed: refused by [hidden]']);
  const listing = fakeHttp();
  listing.client.listTools = async () => {
    throw new Error('the MCP server refused tools/list: no');
  };
  connectors.http = listing.connect;
  const unlisted = await openWith(target, { secrets: { GH_TOKEN: SECRET } });
  assert.deepEqual(unlisted.result, { ok: false, error: 'the MCP server could not be reached; the reason is in the start terminal' });
  assert.deepEqual(unlisted.said, ['the MCP server failed: the MCP server refused tools/list: no']);
  assert.deepEqual(listing.calls.at(-1), { closed: true });
  // The real HTTP transport: a server that cannot be reached skips the target, the reason in the terminal.
  connectors.http = savedConnectors.http;
  limits.connectMs = 2000;
  const unreached = await openWith(validated({ url: 'http://127.0.0.1:9/mcp', login: 'token', tokenEnv: 'GH_TOKEN' }), { secrets: { GH_TOKEN: SECRET } });
  assert.deepEqual(unreached.result, { ok: false, error: 'the MCP server could not be reached; the reason is in the start terminal' });
  assert.deepEqual(unreached.said, ['the MCP server failed: the MCP server could not be reached for server/discover']);
  // A closed port: the reason is in the terminal text.
  const probe = net.createServer();
  await new Promise((resolve) => {
    probe.listen(0, '127.0.0.1', resolve);
  });
  const { port } = probe.address();
  await new Promise((resolve) => {
    probe.close(resolve);
  });
  const refused = await openWith(validated({ url: `http://127.0.0.1:${port}/mcp`, login: 'token', tokenEnv: 'GH_TOKEN' }), { secrets: { GH_TOKEN: SECRET } });
  assert.deepEqual(refused.said, ['the MCP server failed: the MCP server could not be reached for server/discover: the connection was refused']);
});

test('the limits of a browser login and the fetch of the kind', () => {
  assert.deepEqual(
    [limits.renewBeforeMs, limits.lockWaitMs, limits.lockStaleMs, limits.loginWaitMs],
    [60000, 30000, 120000, 300000],
  );
  assert.equal(connectors.fetch, globalThis.fetch);
});

test('answerOf: a 403 for a missing scope names the scopes the server asks for, else more scopes', () => {
  const at = {
    maxBytes: 100000, seconds: 5, hidden: [SECRET], oauth: true,
  };
  const lacking = (scope) => answerOf({
    httpError: { status: 403, retryAfter: null, challenge: { error: 'insufficient_scope', scope, resourceMetadata: null } },
  }, at).stderr;
  const asks = (what) => `the login does not allow this: the server asks for ${what}; add them to "scopes" and start again`;
  assert.equal(lacking('dns.read dns.write'), asks('dns.read dns.write'));
  assert.equal(lacking('  user:read   dns.read '), asks('user:read dns.read'));
  const twenty = Array.from({ length: 20 }, (_, i) => `s${i}`);
  assert.equal(lacking(twenty.join(' ')), asks(twenty.join(' ')));
  for (const scope of [null, '', '   ', [...twenty, 's20'].join(' '), 'dns.read a\\b', 'x'.repeat(129), `${SECRET}"`]) {
    assert.equal(lacking(scope), asks('more scopes'), String(scope));
  }
  assert.equal(lacking(`dns.read ${SECRET}`), asks('dns.read [hidden]'));
  assert.deepEqual(answerOf({ httpError: { status: 403, retryAfter: null, challenge: null } }, at), {
    exitCode: 1, stdout: '', stderr: 'the MCP server answered HTTP 403',
  });
  assert.deepEqual(answerOf({
    httpError: { status: 401, retryAfter: null, challenge: { error: 'insufficient_scope', scope: 'dns.read', resourceMetadata: null } },
  }, at).stderr, 'the MCP server answered HTTP 401');
  assert.deepEqual(answerOf({
    httpError: { status: 403, retryAfter: null, challenge: { error: 'invalid_token', scope: 'dns.read', resourceMetadata: null } },
  }, at).stderr, 'the MCP server answered HTTP 403');
});

test('a 403 for a missing scope names the scopes only for an oauth login: every other login gets the HTTP status', async () => {
  const lacking = { httpError: { status: 403, retryAfter: null, challenge: { error: 'insufficient_scope', scope: 'dns.read dns.write', resourceMetadata: null } } };
  const at = { maxBytes: 100000, seconds: 5, hidden: [] };
  for (const more of [{}, { oauth: false }]) {
    assert.equal(answerOf(lacking, { ...at, ...more }).stderr, 'the MCP server answered HTTP 403');
  }
  assert.match(answerOf(lacking, { ...at, oauth: true }).stderr, /^the login does not allow this: the server asks for dns\.read dns\.write;/);
  // Through perform: a token login and a none login keep the status; an open with a login object gets the scope text.
  for (const [entry, secrets, login] of [
    [{ login: 'token', tokenEnv: 'GH_TOKEN' }, { GH_TOKEN: SECRET }, undefined],
    [{ login: 'none' }, {}, undefined],
    [{ login: 'token', tokenEnv: 'GH_TOKEN' }, { GH_TOKEN: SECRET }, { ended: null }],
  ]) {
    const fake = fakeHttp({ call: lacking });
    connectors.http = fake.connect;
    const target = validated({ url: 'https://api.example.com/mcp', ...entry });
    const { opened } = await openWith(target, { secrets });
    if (login !== undefined) opened.live.login = login;
    const { stderr } = await mcp.perform(target, {}, {
      timeoutMs: 1000, maxBytes: 100000, signal: new AbortController().signal, input: { tool: 'get_issue', arguments: { issue_key: 'A-1' } }, opened,
    });
    if (login === undefined) assert.equal(stderr, 'the MCP server answered HTTP 403', entry.login);
    else assert.match(stderr, /^the login does not allow this: the server asks for dns\.read dns\.write;/);
  }
});

const REFUSED_TEXT = 'the target jira is not available: its login must be renewed by the owner';
const TOKEN_REFUSED = 'the server refused the token';

test('a refused target: probe says down without a ping, downMessage gives the reason, a call is not sent; hiddenNow is live.hidden', async () => {
  const fake = fakeHttp();
  connectors.http = fake.connect;
  const target = validated({ url: 'https://api.example.com/mcp', login: 'token', tokenEnv: 'GH_TOKEN' });
  const { opened } = await openWith(target, { secrets: { GH_TOKEN: SECRET } });
  assert.equal(mcp.hiddenNow(opened), opened.live.hidden);
  fake.client.health = async () => assert.fail('pinged after the refusal');
  fake.client.callTool = async () => assert.fail('a call sent after the refusal');
  limits.pingEveryMs = 300000;
  assert.equal(await mcp.probe(target, { opened }), 'up');
  assert.equal(mcp.refusedReason(opened), null);
  opened.live.refused = TOKEN_REFUSED;
  assert.equal(mcp.refusedReason(opened), TOKEN_REFUSED);
  assert.equal(await mcp.probe(target, { opened }), 'down');
  assert.equal(mcp.downMessage(target, 'down', opened), TOKEN_REFUSED);
  assert.deepEqual(await mcp.perform(target, {}, {
    timeoutMs: 1000, maxBytes: 100, signal: new AbortController().signal, input: { tool: 'get_issue', arguments: { issue_key: 'A-1' } }, opened,
  }), { exitCode: 1, stdout: '', stderr: REFUSED_TEXT });
});

test('a 401 whose renewal gave true but whose resend could not make its header: the call was sent and refused', { timeout: 30000 }, async (t) => {
  const good = new Set(['T1']);
  const server = await startHttpStandIn({
    oauth: { authServer: 'http://127.0.0.1:9', accept: (token) => (good.has(token) ? 'ok' : 'refused') },
  });
  t.after(() => server.close());
  let ended = false;
  // The real engine, with a header and a renewal whose renewal ends the header between the 401 and the resend.
  connectors.http = (options) => savedConnectors.http({
    ...options,
    headers: async () => {
      if (ended) throw new Error('the header cannot be made');
      return { authorization: 'Bearer T1' };
    },
    onUnauthorized: async () => {
      ended = true;
      return true;
    },
  });
  const target = validated({
    url: server.url, login: 'token', tokenEnv: 'GH_TOKEN', allow: ['tool_1'],
  });
  const { opened } = await openWith(target, { secrets: { GH_TOKEN: SECRET } });
  good.clear();
  const answer = await mcp.perform(target, {}, {
    timeoutMs: 10000, maxBytes: 1000, signal: new AbortController().signal, input: { tool: 'tool_1', arguments: {} }, opened,
  });
  assert.deepEqual(answer, { exitCode: 1, stdout: '', stderr: REFUSED_TEXT });
  assert.equal(opened.live.refused, TOKEN_REFUSED);
  assert.equal(server.requests().filter((request) => request.message?.method === 'tools/call').length, 1);
});

test('a call while another call refuses the target: only a 401 or a header never made gives the fixed text', { timeout: 30000 }, async () => {
  const fake = fakeHttp();
  connectors.http = fake.connect;
  const target = validated({ url: 'https://api.example.com/mcp', login: 'token', tokenEnv: 'GH_TOKEN' });
  const { opened } = await openWith(target, { secrets: { GH_TOKEN: SECRET } });
  const ctx = {
    timeoutMs: 1000, maxBytes: 100, signal: new AbortController().signal, input: { tool: 'get_issue', arguments: { issue_key: 'A-1' } }, opened,
  };
  // While this call is under way, another call meets the refusal; then this call's own outcome comes.
  const answer = async (outcome) => {
    opened.live.refused = null;
    fake.client.callTool = async () => {
      opened.live.refused = TOKEN_REFUSED;
      return outcome;
    };
    return mcp.perform(target, {}, ctx);
  };
  const failed = (stderr) => ({ exitCode: 1, stdout: '', stderr });
  assert.deepEqual(await answer({ httpError: { status: 401, retryAfter: null, challenge: null } }), failed(REFUSED_TEXT));
  assert.deepEqual(await answer({ unreachable: true, notSent: true }), failed(REFUSED_TEXT));
  // Every other outcome keeps its own answer.
  assert.deepEqual(await answer({ rpcError: { code: -32000, message: 'the issue is locked' } }), failed('the MCP server answered with an error: the issue is locked'));
  assert.deepEqual(await answer({ httpError: { status: 500, retryAfter: null } }), failed('the MCP server answered HTTP 500'));
  assert.deepEqual(await answer({ httpError: { status: 429, retryAfter: 30 } }), failed('the MCP server answered HTTP 429, retry after 30 seconds'));
  assert.deepEqual(await answer({ httpError: { status: 403, retryAfter: null, challenge: null } }), failed('the MCP server answered HTTP 403'));
  assert.deepEqual(await answer({ unreachable: true }), failed('the MCP server could not be reached'));
  assert.deepEqual(await answer({ unreachable: true, reason: 'the connection was refused' }), failed('the MCP server could not be reached: the connection was refused'));
  assert.deepEqual(await answer({ cutOff: true }), failed('the answer of the MCP server was cut off'));
  assert.deepEqual(await answer({ tooLarge: true }), failed('the answer of the MCP server was too large to read'));
  const late = await answer({ timedOut: true });
  assert.equal(late.exitCode, null);
  assert.equal(late.timedOut, true);
  assert.equal(late.stderr, 'the MCP server did not answer within 1 seconds');
  assert.deepEqual(await answer({ result: { content: [{ type: 'text', text: 'done' }] } }), {
    exitCode: 0, stdout: 'done', stderr: '', truncated: false,
  });
  // A header never made while the target is not refused is a server out of reach, as before.
  opened.live.refused = null;
  fake.client.callTool = async () => ({ unreachable: true, notSent: true });
  assert.deepEqual(await mcp.perform(target, {}, ctx), failed('the MCP server could not be reached'));
  // The next call after a refusal gets the fixed text, and is not sent.
  opened.live.refused = TOKEN_REFUSED;
  fake.client.callTool = async () => assert.fail('a call sent after the refusal');
  assert.deepEqual(await mcp.perform(target, {}, ctx), failed(REFUSED_TEXT));
});

const PIECE = 'ghp_MARKERpath1234';
const QUERY = 'MARKERquery-value-77';

test('a url with a secret in its path or its query: warnings by place, the record and the opening line without it, answers hide it', async () => {
  const target = validated({ url: `https://api.example.com/hook/${PIECE}/mcp?tools=all&code=${QUERY}&id=${QUERY}x&sig=v1`, login: 'none' });
  const warnings = mcp.ruleWarnings(target);
  assert.deepEqual(warnings.map((text) => text.split(':')[0]), ['url.path[1]', 'url.query[1]', 'url.query[2]', 'url.query[3]']);
  assert.match(warnings[0], /^url\.path\[1\]: looks like a secret; the log and session\.json show it as \[hidden\]/);
  assert.match(warnings[1], /^url\.query\[1\]: its value looks like a secret; /);
  assert.match(warnings[3], /^url\.query\[3\]: its name looks like a secret; /);
  assert.ok(!warnings.join('\n').includes(PIECE) && !warnings.join('\n').includes(QUERY));
  assert.equal(mcp.openingMessage(target), 'https://api.example.com/hook/[hidden]/mcp, no login');
  const fake = fakeHttp();
  connectors.http = fake.connect;
  const { result, opened } = await openWith(target);
  assert.equal(result.ok, true);
  const recorded = mcp.record(opened);
  assert.equal(recorded.url, 'https://api.example.com/hook/[hidden]/mcp');
  assert.ok(!JSON.stringify(recorded).includes(QUERY));
  // The real address, with its query, is what is connected to; the connect hides the pieces and the values of 8 or more characters.
  assert.equal(fake.calls[0].connect.url, target.url);
  const hidden = fake.calls[0].connect.hidden;
  for (const text of [PIECE, QUERY, `${QUERY}x`]) assert.ok(hidden.includes(text), text);
  assert.ok(!hidden.includes('v1') && !hidden.includes('all'));
  assert.deepEqual(mcp.hiddenNow(opened).filter((text) => text.includes('MARKER')), [PIECE, QUERY, `${QUERY}x`]);
  // A server that says the address back: hidden in an answer.
  const said = answerOf({ result: { content: [{ type: 'text', text: `at /hook/${PIECE}/mcp?code=${QUERY}` }] } }, { maxBytes: 1000, seconds: 5, hidden: mcp.hiddenNow(opened) }).stdout;
  assert.equal(hideSecrets(said, mcp.hiddenNow(opened)), 'at /hook/[hidden]/mcp?code=[hidden]');
});

test('a plain env value of a local server that looks like a secret gets a warning by its name, never the value', () => {
  const local = validated({
    command: ['server'],
    env: {
      A_TOKEN: 'short', B_SETTING: 'ghp_MARKERenv123456', C_NOTE: 'team1', D_ID: 'abcdefghij0123456789', E_PLAIN_PASSWORD: { fromEnv: 'E_VAR' },
    },
  });
  assert.deepEqual(mcp.ruleWarnings(local), [
    'env.A_TOKEN: holds a plain text, but its name looks like a secret; write { "from": "secret", "key": NAME } so that start holds it and hides it',
    'env.B_SETTING: holds a plain text that looks like a secret; write { "from": "secret", "key": NAME } so that start holds it and hides it',
  ]);
});

test('a local server hides the percent and form forms of a secret, and the token after a scheme word', () => {
  const local = validated({ command: ['server'], env: { T: { fromEnv: 'T_VAR' } } });
  const forms = mcp.hiddenForms(local, { T_VAR: 'a b/c d-e-f' });
  for (const form of ['a%20b%2Fc%20d-e-f', 'a%20b%2fc%20d-e-f', 'a+b%2Fc+d-e-f']) assert.ok(forms.includes(form), form);
  assert.ok(mcp.hiddenForms(local, { T_VAR: 'Token abcdefgh' }).includes('abcdefgh'));
});
