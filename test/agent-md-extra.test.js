import test from 'node:test';
import assert from 'node:assert/strict';
import { agentMdText, claudeCommand, connectCommand, connectHint, mcpConfig, shellWord } from '../src/cli/agent-md.js';

test('mcpConfig names the node binary, the flag that turns the inspector signal off, and the bin script', () => {
  assert.deepEqual(mcpConfig('/usr/bin/node', '/x/bin/ksproxy.js'), {
    mcpServers: { ksproxy: { command: '/usr/bin/node', args: ['--disable-sigusr1', '/x/bin/ksproxy.js', 'mcp'] } },
  });
});

test('claudeCommand gives the line for the default, for a project and for every project, with the words of mcpConfig', () => {
  const [node, bin] = ['/usr/bin/node', '/x/bin/ksproxy.js'];
  assert.equal(claudeCommand(node, bin), `claude mcp add ksproxy -- ${node} --disable-sigusr1 ${bin} mcp`);
  assert.equal(claudeCommand(node, bin, { project: 'shop' }), `claude mcp add ksproxy -- ${node} --disable-sigusr1 ${bin} mcp --project shop`);
  assert.equal(
    claudeCommand(node, bin, { everyProject: true }),
    `claude mcp add -s user ksproxy -- ${node} --disable-sigusr1 ${bin} mcp --all-projects`,
  );
  for (const project of [null, 'shop']) {
    const { command, args } = mcpConfig(node, bin, project).mcpServers.ksproxy;
    assert.ok(claudeCommand(node, bin, { project }).endsWith(` -- ${[command, ...args].join(' ')}`));
  }
  assert.deepEqual(mcpConfig(node, bin, null, true).mcpServers.ksproxy.args, ['--disable-sigusr1', bin, 'mcp', '--all-projects']);
});

test('shellWord leaves safe words and quotes the others with single quotes', () => {
  for (const word of ['/usr/bin/node', 'a_b-c.d/e:f@g%h+i=j,k', '--project']) assert.equal(shellWord(word), word);
  assert.equal(shellWord('/my dir/node'), "'/my dir/node'");
  assert.equal(shellWord("/it's here/node"), "'/it'\\''s here/node'");
  assert.equal(shellWord('a$b'), "'a$b'");
  assert.equal(shellWord(''), "''");
  assert.equal(claudeCommand('/my dir/node', '/x/bin/ksproxy.js'), "claude mcp add ksproxy -- '/my dir/node' --disable-sigusr1 /x/bin/ksproxy.js mcp");
});

test('connectHint names the command for the default project, a project and every project', () => {
  assert.equal(connectHint(), 'Connect your agent (once): ksproxy mcp-template claude');
  assert.equal(connectCommand({ project: 'shop' }), 'ksproxy mcp-template claude --project shop');
  assert.equal(connectHint({ project: 'shop' }), 'Connect your agent (once): ksproxy mcp-template claude --project shop');
  assert.equal(connectHint({ everyProject: true }), 'Connect your agent (once): ksproxy mcp-template claude --all-projects');
});

test('targets without a description get a plain heading', () => {
  const text = agentMdText({
    targets: [
      { kind: 'ssh', name: 'web1', description: '', allow: ['uptime'] },
      {
        kind: 'kubernetes', name: 'lab', description: '', allow: ['get ...'], manifestRoots: [], state: 'up',
      },
    ],
  });
  assert.match(text, /^### ssh server `web1`$/m);
  assert.match(text, /^### Kubernetes cluster `lab`$/m);
});

test('targets with a description show it in the heading', () => {
  const text = agentMdText({
    targets: [
      { kind: 'ssh', name: 'web1', description: 'web box', allow: 'any' },
      {
        kind: 'kubernetes', name: 'lab', description: 'lab cluster', allow: ['get ...'], manifestRoots: [], state: 'up',
      },
    ],
  });
  assert.match(text, /^### ssh server `web1` - web box$/m);
  assert.match(text, /^### Kubernetes cluster `lab` - lab cluster$/m);
});

test('a cluster with manifest folders lists them and does not say file flags are refused', () => {
  const text = agentMdText({
    targets: [{
      kind: 'kubernetes',
      name: 'lab',
      description: '',
      allow: ['apply -f *'],
      manifestRoots: ['/srv/manifests', '/srv/more'],
      state: 'up',
    }],
  });
  assert.ok(text.includes('each take one regular file (not a directory) inside: /srv/manifests, /srv/more'));
  assert.ok(!text.includes('File flags (`-f`, `--patch-file`) are refused'));
});

test('a cluster without manifest folders says file flags are refused, and a down state is reported', () => {
  const text = agentMdText({
    targets: [{
      kind: 'kubernetes', name: 'lab', description: '', allow: [], manifestRoots: [], state: 'auth',
    }],
  });
  assert.ok(text.includes('File flags (`-f`, `--patch-file`) are refused: this cluster has no manifest folders configured.'));
  assert.ok(text.includes('Connection state is `auth`'));
});

test('an ssh target with a rule list explains the word rules, and "any" does not', () => {
  const restricted = agentMdText({ targets: [{ kind: 'ssh', name: 'a', description: '', allow: ['df -h'] }] });
  const open = agentMdText({ targets: [{ kind: 'ssh', name: 'a', description: '', allow: 'any' }] });
  assert.ok(restricted.includes('A command is plain words only'));
  assert.ok(!open.includes('A command is plain words only'));
});

test('the kubernetes section lists every output format the code accepts', () => {
  const text = agentMdText({
    targets: [{ kind: 'kubernetes', name: 'lab', description: '', allow: ['get ...'], manifestRoots: [], state: 'up' }],
  });
  assert.ok(text.includes('Output formats are `json`, `yaml`, `wide`, `name`, `jsonpath=...`, `jsonpath-as-json=...` and `custom-columns=...`.'));
});

test('inside a program file there is no script: the command is the program alone, without the flags of Node', () => {
  const program = '/home/a b/.local/bin/ksproxy';
  assert.deepEqual(mcpConfig(program, null), { mcpServers: { ksproxy: { command: program, args: ['mcp'] } } });
  assert.deepEqual(mcpConfig(program, null, 'shop').mcpServers.ksproxy.args, ['mcp', '--project', 'shop']);
  assert.deepEqual(mcpConfig(program, null, null, true).mcpServers.ksproxy.args, ['mcp', '--all-projects']);
  assert.equal(claudeCommand(program, null, { project: 'shop' }), `claude mcp add ksproxy -- '${program}' mcp --project shop`);
  assert.equal(claudeCommand('/p/ksproxy', null, { everyProject: true }), 'claude mcp add -s user ksproxy -- /p/ksproxy mcp --all-projects');
});
