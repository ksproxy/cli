// A word that a rule of a cluster writes opens the built-in check that refuses it; a wildcard, a part of a regex that
// is not written out and "any" open nothing (the rule "never wider").
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { withCaseGroups } from '../src/rules/allowlist.js';
import kubernetesKind from '../src/kinds/kubernetes/index.js';
import {
  REJECT_PATHS, hardRefusalDetail, proxyArgs, rejectPaths,
} from '../src/kinds/kubernetes/cluster.js';
import { steady } from './steady.js';
import { tempDir } from './temp.js';

// A test whose rules hold a group such as (?i:, which Node.js 24 refuses: it tests the reading of the rule on every
// Node.js, with that check off.
const caseTest = (name, fn) => test(name, () => withCaseGroups(fn));

const decide = (allow, args, extra = {}) => steady(() => kubernetesKind.decide({ manifestRoots: [], allow, ...extra }, args));
const allowedBy = (allow, args, extra) => decide(allow, args, extra).allowed;
const NOT_NAMED = 'no rule of this target names it';

const EXEC = ['exec', 'web1', '--', 'ls', '-la', '/app'];

test('exec web1 -- ls -la /app is allowed only by a rule that names exec', () => {
  assert.deepEqual(decide(['exec ...'], EXEC), { allowed: true, rule: 'exec ...' });
  assert.equal(allowedBy(['exec * -- ls ...'], EXEC), true);
  assert.equal(allowedBy(['regex(exec \\S+ -- ls .*)'], EXEC), true);
  for (const allow of [['get ...'], ['* ...'], ['regex(.*)'], ['regex(\\S+ .*)'], 'any']) {
    assert.deepEqual(decide(allow, EXEC), {
      allowed: false, reason: `the "exec" command is not allowed here: ${NOT_NAMED}`, short: 'verb "exec" unavailable',
    }, JSON.stringify(allow));
  }
});

test('a rule that names the verb exec lets its command words through, also a secret-looking one', () => {
  assert.equal(allowedBy(['exec * -- cat ...'], ['exec', 'web1', '--', 'cat', 'secrets.txt']), true);
  assert.equal(allowedBy(['exec ...'], ['exec', 'web1', '--', 'sh', '-c', 'kubectl --context x get secrets']), true);
  // Before the "--" the secret test still holds.
  assert.equal(decide(['exec ...'], ['exec', 'secrets', '--', 'ls']).short, 'secret resource');
  // A "--" after a flag is the value of that flag for kubectl: refused under every rule.
  assert.equal(decide(['exec * -c -- ...'], ['exec', 'web1', '-c', '--', 'ls']).short, 'bare "--"');
  assert.equal(decide(['exec ...'], ['exec', 'web1', '--kubeconfig', '/x', '--', 'ls']).short, 'flag --kubeconfig unavailable');
  // -i and -t are flags outside the list: the rule must write them.
  assert.equal(decide(['exec ...'], ['exec', 'web1', '-i', '--', 'sh']).short, 'flag -i unavailable');
  // The word before "--" may not be a flag, so a flag goes before the pod.
  assert.equal(decide(['exec * -i -- ...'], ['exec', 'web1', '-i', '--', 'sh']).short, 'bare "--"');
  assert.equal(allowedBy(['exec -i * -- ...'], ['exec', '-i', 'web1', '--', 'sh']), true);
  assert.equal(allowedBy(['exec -it * -- ...'], ['exec', '-it', 'web1', '--', 'sh']), true);
});

test('get secrets is allowed by a rule that writes secrets, and by nothing else', () => {
  assert.deepEqual(decide(['get secrets ...'], ['get', 'secrets', '-n', 'shop']), { allowed: true, rule: 'get secrets ...' });
  assert.equal(allowedBy(['regex(get secrets -n \\S+)'], ['get', 'secrets', '-n', 'shop']), true);
  for (const allow of [['get ...'], ['get * ...'], ['regex(get .*)'], ['regex(get \\S+ -n shop)'], 'any']) {
    assert.deepEqual(decide(allow, ['get', 'secrets', '-n', 'shop']), {
      allowed: false, reason: `a secret resource is not allowed here: ${NOT_NAMED}`, short: 'secret resource',
    }, JSON.stringify(allow));
  }
  // The word is named only where the rule writes it.
  assert.equal(decide(['get secrets *'], ['get', 'secrets', 'secret']).short, 'secret resource');
  assert.equal(allowedBy(['get pods,secrets'], ['get', 'pods,secrets']), true);
});

test('a flag outside the list is allowed where the rule writes it', () => {
  const args = ['get', 'pods', '--as', 'admin'];
  assert.equal(decide(['get ...'], args).reason, `the flag --as is not allowed here: ${NOT_NAMED}`);
  assert.equal(decide(['get ...'], args).short, 'flag --as unavailable');
  assert.equal(allowedBy(['get pods --as *'], args), true);
  assert.equal(allowedBy(['get pods --as=admin'], ['get', 'pods', '--as=admin']), true);
  assert.equal(allowedBy(['regex(get pods --as \\S+)'], args), true);
  assert.equal(allowedBy(['get --raw *'], ['get', '--raw', '/api/v1/nodes']), true);
});

test('config and the flags that pick another cluster stay refused under every rule, also one that writes them', () => {
  const contextText = 'the flag --context is set by ksproxy for this target and cannot be given';
  const configText = 'the "config" command is not available through this proxy: it works on the session file of ksproxy, not on the cluster';
  const cases = [
    [['get', 'pods', '--context', 'other'], ['get pods --context other', 'get ...', 'regex(get pods --context other)'], contextText],
    [['get', 'pods', '--context=other'], ['get pods --context=other'], contextText],
    [['get', 'pods', '--kubeconfig', '/x'], ['get pods --kubeconfig /x'], 'the flag --kubeconfig is set by ksproxy for this target and cannot be given'],
    [['get', 'pods', '--cluster=x'], ['get pods --cluster=x'], 'the flag --cluster is set by ksproxy for this target and cannot be given'],
    [['get', 'pods', '--user', 'x'], ['get pods --user x'], 'the flag --user is set by ksproxy for this target and cannot be given'],
    [['config', 'view'], ['config view', 'config ...', 'regex(config view)'], configText],
  ];
  for (const [args, rules, reason] of cases) {
    for (const allow of [...rules.map((r) => [r]), 'any']) {
      const decision = decide(allow, args);
      assert.equal(decision.allowed, false, `${args.join(' ')} under ${JSON.stringify(allow)}`);
      assert.equal(decision.reason, reason, args.join(' '));
      assert.equal(decision.unmatched, undefined);
    }
  }
  assert.equal(decide(['exec web1 --user x -- ls'], ['exec', 'web1', '--user', 'x', '--', 'ls']).reason,
    'the flag --user is set by ksproxy for this target and cannot be given');
});

test('cp: a path on this machine must be written in the rule', () => {
  const args = ['cp', 'web1:/tmp/a', '/tmp/b'];
  assert.equal(allowedBy(['cp * /tmp/b'], args), true);
  assert.deepEqual(decide(['cp * *'], args), {
    allowed: false, reason: 'a path on this machine must be written in the rule for "cp"', short: 'cp: local path not named',
  });
  assert.equal(decide(['cp ...'], ['cp', '/etc/hosts', 'web1:/tmp/h']).short, 'cp: local path not named');
  assert.equal(allowedBy(['cp /tmp/a *'], ['cp', '/tmp/a', 'web1:/tmp/a']), true);
  // After "--" every word is a path, also one that starts with "-".
  assert.equal(decide(['cp -- ...'], ['cp', '--', '-x', 'web1:/tmp/a']).short, 'cp: local path not named');
  assert.equal(allowedBy(['cp -- -x *'], ['cp', '--', '-x', 'web1:/tmp/a']), true);
  assert.equal(decide(['cp ...'], args).short, 'cp: local path not named');
  assert.equal(decide(['* ...'], args).short, 'verb "cp" unavailable');
});

test('"--" must be named and after a word that is not a flag, and only the first one counts', () => {
  const kube = ['get', 'pods', '-l', '--', '--kubeconfig', 'x'];
  for (const allow of [['get ...'], ['get pods -l -- ...'], ['get pods -l -- --kubeconfig x'], ['regex(get pods -l -- --kubeconfig x)'], 'any']) {
    assert.deepEqual(decide(allow, kube), {
      allowed: false, reason: '"--" must be written in a rule, after a word that is not a flag', short: 'bare "--"',
    }, JSON.stringify(allow));
  }
  assert.equal(decide(['get -- ...'], ['get', '--', 'secrets']).short, 'secret resource');
  assert.equal(allowedBy(['get -- ...'], ['get', '--', 'pods']), true);
  assert.equal(decide(['get ...'], ['get', '--', 'pods']).short, 'bare "--"');
  // After the first "--" no word is a flag.
  assert.equal(allowedBy(['get -- ...'], ['get', '--', 'pods', '--', '--bogus']), true);
  // A "--" that -o takes as its value is not the end of the flags.
  assert.equal(decide(['get pods -o -- ...'], ['get', 'pods', '-o', '--', '--context', 'x']).short, 'flag --context unavailable');
});

test('create token, cluster-info dump, the word after auth and edit-last-applied open when every word is named', () => {
  const cases = [
    [['create', 'token', 'sa'], 'create token *', 'create token', '"create token" is not allowed here: it would hand out a credential, and no rule of this target names it'],
    [['cluster-info', 'dump'], 'cluster-info dump', 'cluster-info dump', '"cluster-info dump" is not allowed here: it writes files and dumps cluster state, and no rule of this target names it'],
    [['auth', 'reconcile', '-n', 'x'], 'auth reconcile ...', 'auth: only can-i, whoami', `only "auth can-i" and "auth whoami" are allowed here, or a word after "auth" that a rule writes: ${NOT_NAMED}`],
    [['apply', 'edit-last-applied', 'x'], 'apply edit-last-applied *', 'opens an editor', '"apply edit-last-applied" is not allowed here: it opens an editor, and no rule of this target names it'],
  ];
  for (const [args, rule, short, reason] of cases) {
    assert.equal(allowedBy([rule], args), true, rule);
    for (const allow of [[`${args[0]} ...`], ['* ...'], [`${args[0]} * ...`], ['regex(.*)'], 'any']) {
      assert.deepEqual(decide(allow, args), { allowed: false, reason, short }, `${rule} ${JSON.stringify(allow)}`);
    }
  }
  // Both words: a rule that writes token but not create does not open it.
  assert.equal(decide(['* token *'], ['create', 'token', 'sa']).short, 'create token');
  assert.equal(decide(['create token ...'], ['create', 'token', 'sa', 'token']).short, 'create token');
  assert.equal(decide(['auth ...'], ['auth']).short, 'auth: only can-i, whoami');
});

test('a combined short flag, the value of -o and --from-file outside create configmap open when named', () => {
  assert.equal(decide(['get ...'], ['get', 'pods', '-ojson']).short, 'combined short flags');
  assert.equal(allowedBy(['get pods -ojson'], ['get', 'pods', '-ojson']), true);
  assert.equal(decide(['get ...'], ['get', 'pods', '-o', 'go-template={{.x}}']).short, 'output format');
  assert.equal(allowedBy(['get pods -o go-template=*'], ['get', 'pods', '-o', 'go-template=*']), true);
  assert.equal(allowedBy(['get pods -o *'], ['get', 'pods', '-o', 'go-template=x']), false);
  assert.equal(allowedBy(['get pods -o=go-template=x'], ['get', 'pods', '-o=go-template=x']), true);
  assert.equal(allowedBy(['get pods --output=go-template=x'], ['get', 'pods', '--output=go-template=x']), true);
  assert.equal(decide(['get pods -o ...'], ['get', 'pods', '-o']).short, 'output format');
  // A combined word that may hold -f keeps the check of manifestRoots: it is refused, named or not.
  assert.equal(decide(['apply -f/etc/hosts'], ['apply', '-f/etc/hosts']).short, 'combined short flags');
  assert.equal(decide(['apply -Rf *'], ['apply', '-Rf', '/etc/hosts']).short, 'combined short flags');
  assert.equal(decide(['apply -Af/etc/hosts'], ['apply', '-Af/etc/hosts']).short, 'combined short flags');
  assert.equal(allowedBy(['get pods -Al=web'], ['get', 'pods', '-Al=web']), true);
  assert.equal(allowedBy(['logs -fp *'], ['logs', '-fp', 'web1']), true);
  assert.equal(allowedBy(['get pods -lapp=frontend'], ['get', 'pods', '-lapp=frontend']), true);
});

test('the path checks of the fields stay, named or not, and say which field is missing', () => {
  const base = fs.realpathSync(tempDir('ks-kube-named-'));
  const file = path.join(base, 'app.yaml');
  fs.writeFileSync(file, 'a: 1\n');
  assert.deepEqual(decide(['apply -f *'], ['apply', '-f', file]), {
    allowed: false,
    reason: '-f is refused because this target has no manifestRoots configured',
    short: 'no manifestRoots',
    needs: 'set "manifestRoots" on the target',
  });
  assert.equal(decide([`apply -f ${file}`], ['apply', '-f', '/etc/hosts'], { manifestRoots: [base] }).allowed, false);
  assert.equal(decide([`apply -f /etc/hosts`], ['apply', '-f', '/etc/hosts'], { manifestRoots: [base] }).short, '-f: outside manifestRoots');
  assert.equal(allowedBy(['apply -f *'], ['apply', '-f', file], { manifestRoots: [base] }), true);
  // --from-file: the word opens its limit to create configmap, never fileRoots.
  assert.deepEqual(decide(['create deployment * --from-file *'], ['create', 'deployment', 'x', '--from-file', file]), {
    allowed: false,
    reason: '--from-file is refused because this target has no fileRoots configured',
    short: 'no fileRoots',
    needs: 'set "fileRoots" on the target',
  });
  assert.deepEqual(decide(['create deployment ...'], ['create', 'deployment', 'x', '--from-file', file]), {
    allowed: false,
    reason: `--from-file is only allowed here as: create configmap NAME --from-file=PATH, or where a rule writes --from-file: ${NOT_NAMED}`,
    short: '--from-file: only create configmap',
  });
  const roots = { fileRoots: [base], protected: [] };
  assert.equal(allowedBy(['create deployment * --from-file *'], ['create', 'deployment', 'x', '--from-file', file], roots), true);
  assert.equal(decide(['create deployment * --from-file *'], ['create', 'deployment', 'x', '--from-file', '/etc/hosts'], roots).short, '--from-file: outside fileRoots');
});

test('never wider: every built-in refusal of today stays refused under a wildcard, an unwritten regex and any', () => {
  const base = fs.realpathSync(tempDir('ks-kube-wide-'));
  const file = path.join(base, 'app.yaml');
  fs.writeFileSync(file, 'a: 1\n');
  const commands = [
    ['exec', 'web1', '--', 'ls'], ['cp', 'web1:/a', '/tmp/b'], ['port-forward', 'web1', '8080'], ['attach', 'web1'],
    ['run', 'x', '--image=busybox'], ['debug', 'web1'], ['config', 'view'], ['edit', 'deploy/x'], ['proxy'],
    ['create', 'token', 'sa'], ['create', '-n', 'x', 'token', 'sa'], ['cluster-info', 'dump'], ['auth', 'reconcile'], ['auth'],
    ['apply', 'edit-last-applied', 'x'], ['get', 'secrets'], ['get', 'pods,secrets'], ['get', '--field-selector=secret'],
    ['get', 'pods', '--', 'x'], ['get', 'pods', '-ojson'], ['get', 'pods', '--as', 'x'], ['get', 'pods', '--context', 'x'],
    ['get', 'pods', '--kubeconfig=/x'], ['get', 'pods', '-s', 'http://x'], ['get', 'pods', '-o', 'go-template=x'],
    ['get', 'pods', '-o'], ['get', 'pods', '-o=go-template=x'], ['create', 'configmap', 'x', '--from-env-file', '/x'],
    ['create', 'deployment', 'x', `--from-file=${file}`], ['apply', '-f', '/etc/hosts'],
    ['apply', '-k', base], ['get', '--raw', '/api'], ['-n', 'x', 'get', 'pods'], ['get', ''], ['get', 'a\nb'],
  ];
  const ruleSets = [
    ['* ...'], ['* * ...'], ['* * * ...'], ['* * * * ...'], ['regex(.*)'], ['regex(\\S+ .*)'], ['regex(\\S+( \\S+)*)'],
    ['get ...', 'create ...', 'apply ...', 'auth ...', 'cluster-info ...'], 'any',
  ];
  for (const args of commands) {
    for (const allow of ruleSets) {
      for (const extra of [{}, { manifestRoots: [base], fileRoots: [base], protected: [] }]) {
        const decision = decide(allow, args, extra);
        assert.equal(decision.allowed, false, `${JSON.stringify(args)} under ${JSON.stringify(allow)}`);
        assert.equal(decision.unmatched, undefined, `${JSON.stringify(args)} is a fixed refusal`);
      }
    }
  }
  // And what passes today still passes under them.
  assert.equal(allowedBy(['* ...'], ['get', 'pods', '-n', 'shop']), true);
  assert.equal(allowedBy('any', ['delete', 'pod', 'x']), true);
  assert.equal(allowedBy(['regex(.*)'], ['apply', '-f', file], { manifestRoots: [base] }), true);
});

test('the gate with nothing named decides as on the base commit', () => {
  assert.equal(hardRefusalDetail(['exec', 'web1', '--', 'ls'], []).short, 'verb "exec" unavailable');
  // A verb outside the list that a rule names takes its "--" with it; a verb of the list does not.
  assert.equal(hardRefusalDetail(['exec', 'web1', '--', 'ls'], [], { named: [true] }), null);
  assert.equal(hardRefusalDetail(['get', '--', 'pods'], [], { named: [true] }).short, 'bare "--"');
  assert.equal(hardRefusalDetail(['get', '--', 'pods'], [], { named: [true, true] }), null);
  assert.equal(hardRefusalDetail(['apply', '-f', '/etc/hosts'], []).short, 'no manifestRoots');
  assert.equal(hardRefusalDetail(['get', 'pods'], []), null);
});

test('a refusal of an unknown verb is not sent to the reviewer, and a review never opens a closed thing', () => {
  const target = { manifestRoots: [], allow: [], review: true };
  const decision = kubernetesKind.decide(target, ['exec', 'web1', '--', 'ls']);
  assert.equal(decision.unmatched, undefined);
  assert.equal(decision.argv, undefined);
  const unlisted = kubernetesKind.decide(target, ['get', 'pods']);
  assert.equal(unlisted.unmatched, true);
  assert.deepEqual(unlisted.argv, ['get', 'pods']);
  assert.equal(kubernetesKind.decide(target, 'get pods').short, 'invalid arguments');
});

test('ruleWarnings adds a warning for a rule that a missing field stops', () => {
  const target = { manifestRoots: [], allow: ['get ...', 'apply -f *', 'create configmap * --from-file *', 'regex(a(b+)+)'] };
  assert.deepEqual(kubernetesKind.ruleWarnings(target), [
    'allow[3]: this pattern can be very slow on some inputs',
    'allow[1]: this rule never allows anything: set "manifestRoots" on the target',
    'allow[2]: this rule never allows anything: set "fileRoots" on the target',
  ]);
  assert.deepEqual(kubernetesKind.ruleWarnings({ manifestRoots: ['/srv'], fileRoots: ['/srv'], allow: ['apply -f *'] }), []);
  assert.deepEqual(kubernetesKind.ruleWarnings({ manifestRoots: [], allow: 'any' }), []);
});

test('the reject list of kubectl proxy drops a path only for what a rule names', () => {
  const [exec, attach, portforward, secrets, token] = REJECT_PATHS.split(',');
  const without = (...gone) => REJECT_PATHS.split(',').filter((p) => !gone.includes(p)).join(',');
  const cases = [
    ['any', REJECT_PATHS],
    [[], REJECT_PATHS],
    [undefined, REJECT_PATHS],
    [['get ...', '* ...', 'regex(.*)', 'regex(\\S+ .*)', 'describe exec', 'get attach'], REJECT_PATHS],
    [['exec ...'], without(exec)],
    [['cp * /tmp/b'], without(exec)],
    [['regex(exec \\S+ -- ls)'], without(exec)],
    [['attach *'], without(attach)],
    [['run ...'], without(attach)],
    [['debug ...'], without(attach)],
    [['port-forward ...'], without(portforward)],
    [['get secrets ...'], without(secrets)],
    [['get pods,secrets'], without(secrets)],
    // A selector value, a flag value and the name of an object open nothing.
    [['get --field-selector=secret'], REJECT_PATHS],
    [['get -l x=secrets'], REJECT_PATHS],
    [['get -n secrets pods'], REJECT_PATHS],
    [['get configmap secret'], REJECT_PATHS],
    [['get * secrets'], REJECT_PATHS],
    // The verb may be *; it must work on resources.
    [['* secrets'], without(secrets)],
    [['* secrets ...'], without(secrets)],
    [['* -A secrets'], without(secrets)],
    [['explain secrets'], REJECT_PATHS],
    [['version secrets'], REJECT_PATHS],
    [['api-resources secrets'], REJECT_PATHS],
    [['auth can-i get secrets'], REJECT_PATHS],
    [['kustomize secrets'], REJECT_PATHS],
    [['proxy secrets'], REJECT_PATHS],
    [['Get secrets'], REJECT_PATHS],
    [['get_x secrets'], REJECT_PATHS],
    [['regex(explain secrets)'], REJECT_PATHS],
    [['describe secret/db'], without(secrets)],
    [['get \\* secrets'], REJECT_PATHS],
    [['get -A secrets'], without(secrets)],
    [['get -- secrets'], without(secrets)],
    [['get pods secret/db'], without(secrets)],
    [['get -o yaml secret/db'], without(secrets)],
    [['regex(get secret db)'], without(secrets)],
    [['regex(get (secrets|pods))'], without(secrets)],
    [['regex(get (pods|secrets) -n \\S+)'], without(secrets)],
    [['regex(get secrets -n \\S+)'], without(secrets)],
    [['regex(get secret/db)'], without(secrets)],
    [['regex(\\S+ secrets)'], REJECT_PATHS],
    [['regex(get \\S+ secrets)'], REJECT_PATHS],
    [['create token *'], without(token)],
    [['create -n kube-system token *'], without(token)],
    [['create * token'], REJECT_PATHS],
    [['create configmap token'], REJECT_PATHS],
    [['create \\* token'], REJECT_PATHS],
    [['regex(create token \\S+)'], without(token)],
    [['regex(create \\S+ token)'], REJECT_PATHS],
    [['create ...', 'get token'], REJECT_PATHS],
    // A regex rule opens a verb path only when its pattern starts with the verb.
    [['regex((exec|attach) \\S+ .*)'], without(exec, attach)],
    [['regex((?:exec|logs) \\S+)'], without(exec)],
    [['regex(get pods|exec web1 -- ls)'], without(exec)],
    [['regex(get pods exec)'], REJECT_PATHS],
    [['regex(get \\S+ exec)'], REJECT_PATHS],
    [['regex(logs (exec|web))'], REJECT_PATHS],
    [['regex(x^exec)'], REJECT_PATHS],
    [['regex(^exec .*)'], without(exec)],
    [['regex(^exec \\S+ -- ls)'], without(exec)],
    [['regex(exec$)'], without(exec)],
    [['regex(get pods|^exec$)'], without(exec)],
    [['regex(exec\\$)'], REJECT_PATHS],
    [['regex(get ^exec)'], REJECT_PATHS],
    // An escaped bar does not split; a class holds a parenthesis; a quantified space and a bare dot end the start.
    [['regex(exec\\|get secrets)'], REJECT_PATHS],
    [['regex([(]x|exec \\S+)'], without(exec)],
    [['regex(exec *-- ls)'], REJECT_PATHS],
    [['regex(exec +web1)'], without(exec)],
    [['regex(get secrets.)'], REJECT_PATHS],
    [['regex(exec. web1)'], REJECT_PATHS],
    [['create configmap x'], REJECT_PATHS],
    [['create -n x secret/token token'], without(secrets)],
    [['regex((exec|attach)? \\S+)'], REJECT_PATHS],
    [['regex(exec(?= ).*)'], REJECT_PATHS],
    [['regex(exec\\b.*)'], REJECT_PATHS],
    [['regex((exec) \\1)'], REJECT_PATHS],
    [['regex(execs? .*)'], REJECT_PATHS],
    // The gate allows only exec " web1" here, a pod name with a space that kubectl cannot reach: the lock counts a
    // command as kubectl reads it, one word between two spaces, so it opens nothing.
    [['regex(exec  web1)'], REJECT_PATHS],
    [['regex(port-forward pod/web1 8080)'], without(portforward)],
    [['regex(get logs\\.old)'], REJECT_PATHS],
    // A bar inside a class does not split the pattern; too many ways to read the start open nothing.
    [['regex(get [|]x|exec \\S+)'], without(exec)],
    [['regex(get [|]exec)'], REJECT_PATHS],
    [['regex(get [\\]|]x|exec \\S+)'], without(exec)],
    [['regex((exec|a|b|c) (a|b|c|d) (a|b|c|d) (a|b|c|d) (a|b|c|d))'], without(exec)],
    [['regex(exec (a|b|c|d) (a|b|c|d) (a|b|c|d) (a|b|c|d) (a|b|c|d) web1)'], without(exec)],
    [['regex(get (a|b|c|d) (a|b|c|d) (a|b|c|d) (a|b|c|d) (a|b|c|d) secret/db)'], REJECT_PATHS],
    [['regex((exec|a|b|c) (a|b|c|d) (a|b|c|d) (a|b|c|d))'], without(exec)],
    [['regex(create .*)'], REJECT_PATHS],
    [['exec ...', 'attach ...', 'port-forward ...', 'get secrets', 'create token x'], '^$'],
  ];
  for (const [allow, expected] of cases) {
    assert.equal(rejectPaths(allow), expected, JSON.stringify(allow));
  }
  assert.deepEqual(proxyArgs('/k.yaml', 8001, '^$'), ['--kubeconfig', '/k.yaml', 'proxy', '--address=127.0.0.1', '--port=8001', '--reject-paths=^$']);
  assert.ok([exec, attach, portforward, secrets, token].every(Boolean));
});

test('the proxy of a cluster rejects the paths its own rules do not open, at the open and at a reconnect', async () => {
  const net = await import('node:net');
  const { fileURLToPath } = await import('node:url');
  const { closeCluster } = await import('../src/kinds/kubernetes/cluster.js');
  const freePort = () => new Promise((resolve) => {
    const server = net.createServer().listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
  const dir = fs.realpathSync(tempDir('ks-kube-reject-'));
  const kubeconfig = path.join(dir, 'kc.yaml');
  fs.writeFileSync(kubeconfig, 'x');
  const log = path.join(dir, 'argv.log');
  const env = {
    ...process.env,
    KSPROXY_KUBECTL: fileURLToPath(new URL('./fixtures/fake-kubectl.js', import.meta.url)),
    KSPROXY_STATE_DIR: dir,
    KSPROXY_FAKE_KUBECTL_ENV_LOG: log,
  };
  const rejectOf = () => fs.readFileSync(log, 'utf8').trim().split('\n').map((line) => JSON.parse(line).argv)
    .map((argv) => argv.find((a) => a.startsWith('--reject-paths=')));
  for (const [allow, reconnect] of [[['exec ...', 'get secrets'], false], ['any', true]]) {
    const target = {
      kind: 'kubernetes', name: 'lab', kubeconfig, proxyPort: await freePort(), tunnel: null, allow,
    };
    const opened = await kubernetesKind.open(target, { sessionDir: dir, env, reconnect });
    assert.equal(opened.ok, true);
    await closeCluster(opened.extras.handle, env);
  }
  assert.deepEqual(rejectOf(), [
    `--reject-paths=${rejectPaths(['exec ...', 'get secrets'])}`,
    `--reject-paths=${REJECT_PATHS}`,
  ]);
  assert.ok(!rejectOf()[0].includes('/exec') && !rejectOf()[0].includes('/secrets') && rejectOf()[0].includes('/attach'));
});

// The path of each guarded verb, as the texts name it.
const PATH_OF = { exec: 'exec', cp: 'exec', attach: 'attach', run: 'attach', debug: 'attach', 'port-forward': 'port-forward' };
const V = (verb) => `this rule names "${verb}", but not as its verb, so the proxy keeps ${PATH_OF[verb]} closed; if "${verb}" is meant as the command, write it first, alone between plain spaces`;
const S = (word) => `this rule names "${word}", but not as a resource that a verb reads, so the proxy keeps secrets closed; if a command of this rule should read secrets, write the verb and the resource first, alone between plain spaces (for example get secrets)`;
const T = 'this rule names "create" and "token", but not as create token, so the proxy keeps tokens closed; if a command of this rule should make a token, write create token first, alone between plain spaces';

test('a rule that writes a guarded word but does not open its path gets one warning, and a rule that works none', () => {
  const warn = (allow) => kubernetesKind.ruleWarnings({ manifestRoots: [], allow });
  assert.deepEqual(warn(['regex(get \\S+ exec)']), [`allow[0]: ${V('exec')}`]);
  assert.deepEqual(warn(['regex(\\S+ cp .*)', 'regex(logs (attach|web))']), [`allow[0]: ${V('cp')}`, `allow[1]: ${V('attach')}`]);
  assert.deepEqual(warn(['regex(get \\S+ secrets)']), [`allow[0]: ${S('secrets')}`]);
  assert.deepEqual(warn(['regex(create \\S+ token)']), [`allow[0]: ${T}`]);
  // Word rules too, and every form of the secret test, and a path of --raw.
  assert.deepEqual(warn(['get pods exec', 'get configmap secret', 'create configmap token', 'get --insecure-skip-tls-verify secrets']), [
    `allow[0]: ${V('exec')}`, `allow[1]: ${S('secret')}`, `allow[2]: ${T}`, `allow[3]: ${S('secrets')}`,
  ]);
  for (const [rule, word] of [
    ['regex(get [a-z]+ secret/db)', 'secret/db'], ['get --raw /api/v1/namespaces/shop/secrets/db', '/api/v1/namespaces/shop/secrets/db'],
    ['get -l x=secrets.v1', 'x=secrets.v1'],
  ]) {
    assert.deepEqual(warn([rule]), [`allow[0]: ${S(word)}`], rule);
  }
  // With a rule of the target that opens secrets, none of them gets a warning about secrets.
  assert.deepEqual(warn(['regex(get [a-z]+ secret/db)', 'regex(get pods\\,secrets)', 'get --raw /api/v1/namespaces/shop/secrets/db', 'get -l x=secrets.v1']), []);
  assert.deepEqual(warn(['explain secrets']), [`allow[0]: ${S('secrets')}`]);
  // Every guarded verb, and a word that is only the name of an object.
  assert.deepEqual(warn(['get pods run', 'logs exec', 'get pod attach', 'get pods port-forward', 'get pods debug']), [
    `allow[0]: ${V('run')}`, `allow[1]: ${V('exec')}`, `allow[2]: ${V('attach')}`, `allow[3]: ${V('port-forward')}`, `allow[4]: ${V('debug')}`,
  ]);
  // A word in a group that may be missing is named too (namedInPattern), and the lock does not read it.
  assert.deepEqual(warn(['regex(logs web1( exec)?)', 'regex(get pods( secrets)?)', 'regex(logs (exec|web1))']), [
    `allow[0]: ${V('exec')}`, `allow[1]: ${S('secrets')}`, `allow[2]: ${V('exec')}`,
  ]);
  // A written \* is the word *, which writes nothing guarded.
  assert.deepEqual(warn(['get \\* exec', 'get \\* pods']), [`allow[0]: ${V('exec')}`]);
  assert.deepEqual(warn([
    'regex(exec \\S+ -- ls .*)', 'regex(get secrets -n \\S+)', 'regex(create token \\S+)', 'regex(get pods)', 'get pods', '* secrets ...',
    'regex(^exec \\S+ -- ls)', 'regex(exec$)', 'get pods,secrets', 'exec * -- cat secrets.txt', 'regex(exec \\S+ -- cat secrets)',
    'delete serviceaccount token', 'regex(get \\S+ token)',
  ]), []);
});

const H = (word, path) => `this rule holds "${word}", but not as plain text that stands apart, so no command names it and the proxy keeps ${path} closed; if it is meant, write it as plain text, with a plain space or an end of the pattern on each side, or a plain "," between resources`;

test('a word that touches an open part of a pattern is not written: the gate refuses, and the rule gets a warning', () => {
  const warn = (allow) => kubernetesKind.ruleWarnings({ manifestRoots: [], allow });
  for (const [rule, args, short, warning] of [
    ['regex(get .*secrets.*)', ['get', 'secrets'], 'secret resource', H('secrets', 'secrets')],
    ['regex(get secrets.*)', ['get', 'secrets'], 'secret resource', H('secrets', 'secrets')],
    ['regex(get .*secrets)', ['get', 'secrets'], 'secret resource', H('secrets', 'secrets')],
    ['regex(get pods,secrets.*)', ['get', 'pods,secrets'], 'secret resource', H('secrets', 'secrets')],
    ['regex(get secrets\\S*)', ['get', 'secrets'], 'secret resource', H('secrets', 'secrets')],
    ['regex(get\\s+secrets)', ['get', 'secrets'], 'secret resource', H('secrets', 'secrets')],
    ['regex(.*exec web1)', ['exec', 'web1'], 'verb "exec" unavailable', H('exec', 'exec')],
    ['regex(exec.* web1)', ['exec', 'web1'], 'verb "exec" unavailable', H('exec', 'exec')],
    ['regex(exec\\S* web1)', ['exec', 'web1'], 'verb "exec" unavailable', H('exec', 'exec')],
    ['regex(create token.*)', ['create', 'token', 'sa'], 'create token', H('token', 'tokens')],
    ['regex(create .*token sa)', ['create', 'token', 'sa'], 'create token', H('token', 'tokens')],
    ['regex(kustomize dir.*)', ['kustomize', 'dir'], 'path not named', null],
  ]) {
    assert.equal(decide([rule], args).short, short, rule);
    assert.deepEqual(warn([rule]), warning === null ? [] : [`allow[0]: ${warning}`], rule);
  }
  // A word that stands alone before an open part is written, and opens its path.
  assert.equal(allowedBy(['regex(exec web1.*)'], ['exec', 'web1']), true);
  assert.deepEqual(warn(['regex(exec web1.*)', 'regex(exec \\S+ -- cat .*secrets)']), []);
  // A word that the pattern writes on its own, or in a group that may be missing, is not "held".
  assert.deepEqual(warn(['regex(get .*token)', 'regex(create .*tokens)']), []);
  assert.deepEqual(warn(['regex(logs web1( exec)?)']), [`allow[0]: ${V('exec')}`]);
  assert.deepEqual(warn(['regex(.*create .*token)', 'regex(logs web1 (?:exec))']), [`allow[0]: ${H('token', 'tokens')}`, `allow[1]: ${V('exec')}`]);
  // An escaped character is that character: regex(get pods\\,secrets) writes pods,secrets and opens secrets, as the
  // gate names it.
  assert.deepEqual(warn(['regex(get pods\\,secrets)', 'regex(get pods,secrets)']), []);
  assert.equal(allowedBy(['regex(get pods\\,secrets)'], ['get', 'pods,secrets']), true);
  assert.equal(rejectPaths(['regex(get pods\\,secrets)']).includes('/secrets'), false);
  assert.deepEqual(warn(['regex(create token\\S* sa)', 'regex(\\S*create token sa)']), [`allow[0]: ${H('token', 'tokens')}`, `allow[1]: ${H('create', 'tokens')}`]);
});

test('a regex rule with "=" or an escaped character in a piece writes the whole command for kustomize', () => {
  for (const [rule, args] of [
    ['regex(kustomize -o=json)', ['kustomize', '-o=json']], ['regex(kustomize (-o=json|-o=yaml))', ['kustomize', '-o=yaml']],
    ['regex(kustomize \\-o json)', ['kustomize', '-o', 'json']], ['kustomize -o=json', ['kustomize', '-o=json']],
  ]) {
    assert.equal(allowedBy([rule], args), true, rule);
  }
  // A group that may be missing is an open part.
  assert.equal(decide(['regex(kustomize -o json( -n x)?)'], ['kustomize', '-o', 'json']).short, 'kustomize: no folder');
  // The lock reads an escaped character as itself.
  assert.equal(rejectPaths(['regex(get secret\\/db)']).includes('/secrets'), false);
});

test('two alternatives that each write one of two words do not open what both open', () => {
  assert.equal(decide(['regex(create \\S+ sa|\\S+ token sa)'], ['create', 'token', 'sa']).short, 'create token');
  assert.equal(allowedBy(['regex(create token sa)'], ['create', 'token', 'sa']), true);
  assert.equal(decide(['regex(apply \\S+ x|\\S+ edit-last-applied x)'], ['apply', 'edit-last-applied', 'x']).short, 'opens an editor');
  assert.equal(allowedBy(['regex(apply edit-last-applied x)'], ['apply', 'edit-last-applied', 'x']), true);
  // The secret test looks at one word only: the alternative that writes secrets opens it, as * secrets does.
  assert.equal(allowedBy(['regex(get \\S+|\\S+ secrets)'], ['get', 'secrets']), true);
  assert.equal(allowedBy(['regex(get secrets)'], ['get', 'secrets']), true);
});

test('kustomize takes only words that the rule writes', () => {
  const text = 'a path on this machine or an address must be written in the rule for "kustomize"';
  for (const word of ['github.com/x/y', 'git@github.com:x/y', 'ssh:x', 'dir', 'x/y']) {
    assert.deepEqual(decide(['kustomize ...'], ['kustomize', word]), { allowed: false, reason: text, short: 'path not named' }, word);
    assert.equal(allowedBy(['kustomize ...'], ['kustomize', '--', word]), false, word);
    assert.equal(allowedBy([`kustomize ${word}`], ['kustomize', word]), true, word);
  }
  // With no folder word kustomize builds the working folder of ksproxy: only a rule with no open part after the verb
  // allows that, and the refusal is fixed (not one of no rule).
  const folder = { allowed: false, reason: 'give kustomize a folder, written in the rule ("." may be written); without one it builds the working folder of ksproxy', short: 'kustomize: no folder' };
  for (const rule of ['kustomize ...', 'kustomize -n shop ...', 'regex(kustomize( \\S+)*)', 'regex(kustomize( -n shop)?)', 'regex(kustomize -n shop|kustomize( \\S+)?)']) {
    assert.deepEqual(decide([rule], ['kustomize', ...(rule.includes('shop') && !rule.includes('(') ? ['-n', 'shop'] : [])]), folder, rule);
  }
  // "any" names nothing, so the verb is refused first; the gate with no rule refuses the folder too.
  assert.equal(decide('any', ['kustomize']).short, 'verb "kustomize" unavailable');
  assert.deepEqual(hardRefusalDetail(['kustomize'], [], { named: [true] }), { reason: folder.reason, short: folder.short });
  for (const [rule, args] of [
    ['kustomize', ['kustomize']], ['kustomize -n shop', ['kustomize', '-n', 'shop']], ['regex(kustomize)', ['kustomize']],
    ['regex(^kustomize$)', ['kustomize']], ['regex(get pods|kustomize)', ['kustomize']], ['regex(kustomize (-n|--namespace) shop)', ['kustomize', '--namespace', 'shop']],
    ['kustomize .', ['kustomize', '.']], ['kustomize --enable-helm deploy', ['kustomize', '--enable-helm', 'deploy']],
  ]) {
    assert.equal(allowedBy([rule], args), true, rule);
  }
  // A folder word that the rule writes: a word after "--", or after a flag that takes no value; the value of a flag
  // is not a folder.
  assert.equal(allowedBy(['kustomize deploy ...'], ['kustomize', 'deploy']), true);
  assert.equal(allowedBy(['kustomize -- deploy ...'], ['kustomize', '--', 'deploy']), true);
  assert.equal(allowedBy(['kustomize -R deploy ...'], ['kustomize', '-R', 'deploy']), true);
  // A flag outside NO_VALUE_FLAGS is read as taking the next word, so the folder goes first.
  assert.deepEqual(decide(['kustomize --enable-helm deploy ...'], ['kustomize', '--enable-helm', 'deploy']), folder);
  assert.equal(allowedBy(['kustomize deploy --enable-helm ...'], ['kustomize', 'deploy', '--enable-helm']), true);
  // The rule of the decision is closed only when it writes this command whole, with nothing open.
  const all = (args, rule) => hardRefusalDetail(args, [], { named: args.map(() => true), rule })?.short ?? null;
  assert.equal(all(['kustomize', '-n', 'shop'], 'kustomize -n *'), folder.short);
  assert.equal(all(['kustomize', '-n', 'shop'], 'kustomize -n shop'), null);
  assert.equal(all(['kustomize', '-n', 'x'], 'regex(kustomize -n shop|kustomize.*)'), folder.short);
  assert.equal(all(['kustomize', '-n', 'shop'], 'regex(kustomize -n shop \\S*)'), folder.short);
  assert.equal(all(['kustomize', '-n', 'shop'], 'regex(kustomize -n (web|shop))'), null);
  assert.equal(all(['kustomize', '-n', 'shop'], 'regex(kustomize|kustomize.*)'), folder.short);
  // A value glued with "=" must be written whole.
  const glued = (flag) => ({ allowed: false, reason: `the value of ${flag} must be written in the rule for "kustomize", as the whole word`, short: 'flag value not named' });
  assert.deepEqual(decide(['kustomize deploy ...'], ['kustomize', 'deploy', '--namespace=x']), glued('--namespace'));
  assert.deepEqual(decide(['kustomize deploy ...'], ['kustomize', 'deploy', '-n=x']), glued('-n'));
  assert.equal(allowedBy(['kustomize deploy --namespace=x'], ['kustomize', 'deploy', '--namespace=x']), true);
  assert.equal(allowedBy(['kustomize deploy -n=x'], ['kustomize', 'deploy', '-n=x']), true);
  // A flag with its value after "=" takes no next word, so the folder may follow it.
  assert.equal(allowedBy(['kustomize -n=x deploy ...'], ['kustomize', '-n=x', 'deploy']), true);
  assert.equal(allowedBy(['kustomize -- --namespace=x'], ['kustomize', '--', '--namespace=x']), true);
  assert.equal(decide(['kustomize -- ...'], ['kustomize', '--', '--namespace=x']).short, 'path not named');
  assert.equal(allowedBy(['get ...'], ['get', 'pods', '--namespace=x']), true);
  // The value of -n is a word too.
  assert.equal(allowedBy(['kustomize ...'], ['kustomize', '-n', 'shop']), false);
  assert.equal(allowedBy(['kustomize -n shop'], ['kustomize', '-n', 'shop']), true);
});

test('"-n x get" can never allow anything and gets a warning', () => {
  assert.deepEqual(kubernetesKind.ruleWarnings({ manifestRoots: [], allow: ['-n x get'] }), [
    'allow[0]: this rule never allows anything: put the verb first (for example: get pods -n web); flags go after it',
  ]);
});

test('a verb outside the list takes only the flags the rule names, and -n', () => {
  assert.equal(decide(['proxy ...'], ['proxy', '-w', '/', '-p', '9999']).allowed, false);
  assert.equal(decide(['proxy ...'], ['proxy', '-w', 'www', '-p', '9999']).reason, `the flag -w is not allowed here: ${NOT_NAMED}`);
  assert.equal(decide(['kustomize ...'], ['kustomize', 'dir', '-o', 'json']).short, 'flag -o unavailable');
  assert.equal(decide(['port-forward ...'], ['port-forward', 'web1', '8080', '--address', '0.0.0.0']).short, 'flag --address unavailable');
  assert.equal(allowedBy(['port-forward ...'], ['port-forward', 'web1', '8080', '-n', 'shop']), true);
  assert.equal(allowedBy(['port-forward ...'], ['port-forward', 'web1', '8080', '--namespace=shop']), true);
  assert.equal(allowedBy(['exec ...'], ['exec', '-n', 'shop', 'web1', '--', 'ls']), true);
  assert.equal(decide(['exec ...'], ['exec', '-c', 'redis', 'web1', '--', 'ls']).short, 'flag -c unavailable');
  assert.equal(allowedBy(['exec -c redis ...'], ['exec', '-c', 'redis', 'web1', '--', 'ls']), true);
  assert.equal(allowedBy(['proxy -p 9999'], ['proxy', '-p', '9999']), true);
  // A verb of the list keeps FLAGS.
  assert.equal(allowedBy(['get ...'], ['get', 'pods', '-w', '-l', 'app=web']), true);
});

test('a verb outside the list takes a path of this machine or an address only where the rule writes it', () => {
  const text = (verb) => `a path on this machine or an address must be written in the rule for "${verb}"`;
  assert.deepEqual(decide(['kustomize ...'], ['kustomize', '/etc']), { allowed: false, reason: text('kustomize'), short: 'path not named' });
  for (const word of ['./dir', '../x', '~/x', '.', 'https://example.com/x']) {
    assert.equal(decide(['kustomize ...'], ['kustomize', word]).reason, text('kustomize'), word);
  }
  assert.equal(allowedBy(['kustomize /srv/shop'], ['kustomize', '/srv/shop']), true);
  assert.equal(allowedBy(['kustomize ...'], ['kustomize', 'dir/sub']), false);
  assert.equal(allowedBy(['port-forward ...'], ['port-forward', 'pod/web1', '8080']), true);
  assert.equal(decide(['proxy --www *'], ['proxy', '--www', '/']).reason, text('proxy'));
  assert.equal(allowedBy(['proxy --www /srv/www'], ['proxy', '--www', '/srv/www']), true);
  // After "--" of exec, run and debug the words are a command for the container.
  assert.equal(allowedBy(['exec ...'], ['exec', 'web1', '--', 'cat', '/etc/hosts']), true);
  assert.equal(allowedBy(['run ...'], ['run', 'x', '--', '/bin/sh']), true);
  assert.equal(decide(['edit ...'], ['edit', '--', '/etc/x']).reason, text('edit'));
  assert.equal(decide(['exec ...'], ['exec', '/x', '--', 'ls']).reason, text('exec'));
});

test('--server, -s and --proxy-url choose where the call goes, in every form, under every rule', () => {
  const cases = [
    [['get', 'pods', '--server', 'http://127.0.0.1:8002'], 'get pods --server *', '--server'],
    [['get', 'pods', '--server=http://127.0.0.1:8002'], 'get pods --server=http://127.0.0.1:8002', '--server'],
    [['get', 'pods', '-s', 'http://x'], 'get pods -s *', '-s'],
    [['get', 'pods', '-s=http://x'], 'get pods -s=http://x', '-s'],
    [['get', 'pods', '-shttp://x'], 'get pods -shttp://x', '-s'],
    [['get', 'pods', '-As', 'http://x'], 'get pods -As *', '-s'],
    [['get', 'pods', '--proxy-url', 'http://x'], 'get pods --proxy-url *', '--proxy-url'],
    [['get', 'pods', '--proxy_url=http://x'], 'get pods --proxy_url=http://x', '--proxy-url'],
    [['exec', 'web1', '-s', 'x', '--', 'ls'], 'exec web1 -s x -- ls', '-s'],
  ];
  for (const [args, rule, flag] of cases) {
    for (const allow of [[rule], ['* ...'], 'any']) {
      const decision = decide(allow, args);
      assert.equal(decision.allowed, false, `${args.join(' ')} under ${JSON.stringify(allow)}`);
    }
    assert.equal(decide([rule], args).reason, `the flag ${flag} chooses where the call goes, which ksproxy decides for this target, and cannot be given`, rule);
  }
  // A combined word that starts with a flag that takes a value holds no -s.
  assert.equal(allowedBy(['get pods -lapp=sales'], ['get', 'pods', '-lapp=sales']), true);
});

test('after "--" the secret test is skipped only for exec, run and debug', () => {
  assert.equal(decide(['edit ...'], ['edit', '--', 'secret', 'db']).short, 'secret resource');
  assert.equal(decide(['edit ...'], ['edit', 'secret', 'db']).short, 'secret resource');
  assert.equal(decide(['port-forward ...'], ['port-forward', '--', 'secret/x', '80']).short, 'secret resource');
  for (const verb of ['exec', 'run', 'debug']) {
    assert.equal(allowedBy([`${verb} ...`], [verb, 'x', '--', 'cat', 'secrets']), true, verb);
  }
});

test('a word rule that can never allow anything gets a warning, and a rule that works none', () => {
  const warn = (allow) => kubernetesKind.ruleWarnings({ manifestRoots: ['/srv'], allow });
  assert.deepEqual(warn(['apply -Rf *', 'get pods --context x', 'config view', 'get pods --server *', 'get ...']), [
    'allow[0]: this rule never allows anything: write -f apart from its path (for example "-f FILE"), so that the path is checked against manifestRoots',
    'allow[1]: this rule never allows anything: the flag --context is set by ksproxy for this target and cannot be given',
    'allow[2]: this rule never allows anything: the "config" command is not available through this proxy: it works on the session file of ksproxy, not on the cluster',
    'allow[3]: this rule never allows anything: the flag --server chooses where the call goes, which ksproxy decides for this target, and cannot be given',
  ]);
  assert.deepEqual(warn(['get pods -l -- ...']), [
    'allow[0]: this rule never allows anything: "--" must be written in a rule, after a word that is not a flag',
  ]);
  assert.deepEqual(kubernetesKind.ruleWarnings({ fileRoots: ['/srv'], allow: ['config ...', 'get ...'] }), [
    'allow[0]: this rule never allows anything: the "config" command is not available through this proxy: it works on the session file of ksproxy, not on the cluster',
  ]);
  assert.deepEqual(warn(['exec ...', 'get pods -o *', 'get -- ...', 'apply -f *', 'cp * *', 'logs -fp *', 'get pods -lapp=sales']), []);
});

test('the agent text names what no rule opens', () => {
  const text = kubernetesKind.agentSection({ name: 'lab', allow: ['get ...'], manifestRoots: [], state: 'up' });
  assert.ok(text.includes('any other verb or flag is refused unless a rule of this cluster writes it; no rule opens `config`, `--kubeconfig`, `--context`, `--cluster`, `--user`, `--server`, `-s` or `--proxy-url`.'), text);
});

// The warnings about the proxy lock (the base may add its own, such as a slow pattern).
const warnOf = (allow) => kubernetesKind.ruleWarnings({ manifestRoots: [], allow }).filter((text) => text.includes('the proxy keeps'));
const PATHS = { exec: '^/api/.*/pods/.*/exec', attach: '^/api/.*/pods/.*/attach', portforward: '^/api/.*/pods/.*/portforward', secrets: '^/api/.*/secrets', token: '^/api/.*/serviceaccounts/.*/token' };
const opens = (rule, key) => !rejectPaths([rule]).split(',').includes(PATHS[key]);

test('a plain word that a group follows or comes before is read by the lock, as the gate names it', () => {
  for (const [rule, args, key] of [
    ['regex(get secrets( -n \\S+)?)', ['get', 'secrets'], 'secrets'],
    ['regex(exec( -i)? web1 -- ls)', ['exec', 'web1', '--', 'ls'], 'exec'],
    ['regex(attach( -i)? web1)', ['attach', 'web1'], 'attach'],
    ['regex(port-forward( web1)? 8080)', ['port-forward', '8080'], 'portforward'],
    ['regex(create token( \\S+)?)', ['create', 'token', 'sa'], 'token'],
    ['regex(get (secrets)( -n x)?)', ['get', 'secrets'], 'secrets'],
    ['regex(get (secrets|configmaps)( .*)?)', ['get', 'secrets'], 'secrets'],
    ['regex(get secrets( -n x)?|get secrets.*)', ['get', 'secrets'], 'secrets'],
    ['regex(exec +web1)', ['exec', 'web1'], 'exec'],
  ]) {
    assert.equal(allowedBy([rule], args), true, rule);
    assert.equal(opens(rule, key), true, rule);
    assert.deepEqual(warnOf([rule]), [], rule);
  }
});

test('the lock opens nothing that the gate cannot name, and reads the resource as a whole word', () => {
  for (const [rule, key] of [
    ['regex(\\* secrets)', 'secrets'], ['\\* secrets', 'secrets'], ['regex(get x=secrets)', 'secrets'], ['get x=secrets', 'secrets'],
    ['get -l=secrets', 'secrets'], ['regex(get secrets ?.*)', 'secrets'], ['regex(exec *-- ls)', 'exec'], ['regex((exec)+ web1)', 'exec'],
  ]) {
    assert.equal(opens(rule, key), false, rule);
  }
  assert.equal(decide(['regex(get secrets ?.*)'], ['get', 'secrets']).short, 'secret resource');
  assert.equal(opens('get pods,secrets', 'secrets'), true);
  assert.equal(opens('get secret/db', 'secrets'), true);
  assert.equal(opens('get secrets.v1', 'secrets'), true);
  assert.equal(opens('* secrets', 'secrets'), true);
});

test('the "holds" warning: only where no command can name the word, and only at the verb or a resource place', () => {
  for (const rule of ['regex(logs exec.*)', 'regex(get pods -l app=exec.*)', 'regex(get [^secrets]+)', 'regex(get secrets( -n x)?|get secrets.*)']) {
    assert.deepEqual(warnOf([rule]), [], rule);
  }
  for (const [rule, word, path] of [
    ['regex(describe secret.*)', 'secret', 'secrets'], ['regex(get\\ssecrets)', 'secrets', 'secrets'], ['regex(get secrets ?.*)', 'secrets', 'secrets'],
    ['regex(get pods\\x2csecrets)', 'secrets', 'secrets'], ['regex(get Secrets.*)', 'Secrets', 'secrets'], ['regex(get .*exec)', null, null],
    ['regex(.*exec web1)', 'exec', 'exec'], ['regex(create token.*)', 'token', 'tokens'], ['regex(\\S*create token sa)', 'create', 'tokens'],
  ]) {
    assert.deepEqual(warnOf([rule]), word === null ? [] : [`allow[0]: ${H(word, path)}`], rule);
  }
});

test('the plain pieces of the lock hold ":" and "@"', () => {
  assert.equal(opens('regex(exec web1 -c=a:b@c)', 'exec'), true);
  assert.equal(allowedBy(['regex(kustomize git@x:y)'], ['kustomize', 'git@x:y']), true);
  assert.equal(allowedBy(['regex(kustomize a:b@c)'], ['kustomize', 'a:b@c']), true);
  assert.equal(opens('regex(get a:b@c secrets)', 'secrets'), false);
  assert.equal(opens('regex(get secrets a:b@c)', 'secrets'), true);
});

// The rule of the lock and the gate: whenever the gate allows a command that needs a path under a rule, the lock has
// the path open for that rule or the rule has a warning; whenever the lock opens a path for a rule, the gate allows
// some command of that path under it.
caseTest('the lock and the gate agree, or the owner is told', () => {
  const rules = [
    'regex(get secrets( -n \\S+)?)', 'regex(exec( -i)? web1 -- ls)', 'regex(attach( -i)? web1)', 'regex(port-forward( web1)? 8080)',
    'regex(create token( \\S+)?)', 'regex(get secrets( -n x)?|get secrets.*)', 'regex(get (secrets)( -n x)?)',
    'regex(get (secrets|configmaps)( .*)?)', 'regex(\\* secrets)', 'regex(get x=secrets)', 'get x=secrets', 'regex(get\\ssecrets)',
    'regex(get pods\\x2csecrets)', 'regex(logs exec.*)', 'regex(get pods -l app=exec.*)', 'regex(get [^secrets]+)',
    'regex(describe secret.*)', 'regex(get secrets ?.*)', 'regex(get .*secrets.*)', 'regex(get secrets.*)', 'regex(get .*secrets)',
    'regex(get pods,secrets.*)', 'regex(.*exec web1)', 'regex(exec.* web1)', 'regex(exec\\S* web1)', 'regex(create token.*)',
    'regex(create .*token sa)', 'regex(exec web1.*)', 'regex(\\S+ secrets)', 'regex(\\S+ exec web1)', 'regex((x |)exec web1)',
    'get * secrets', '* secrets', '* secrets ...', 'get secrets', 'exec ...', 'regex(exec +web1)', 'regex(exec *-- ls)',
    'regex(get pods,secrets)', 'regex(get pods\\,secrets)', 'regex(logs web1( exec)?)', 'regex((exec|attach) \\S+)', 'regex(^exec$)',
    'regex(get (a|b|c|d) (a|b|c|d) (a|b|c|d) (a|b|c|d) (a|b|c|d) secret/db)', 'create token *', 'regex(create \\S+ token)',
    'regex(\\S+ cp .*)', 'regex(get \\S+ exec)', 'get configmap secret', 'regex(get secret\\/db)', 'regex(.*)', '* ...', 'regex(\\S+( \\S+)*)',
    'regex((?i:exec) web1)', 'regex(get (?i:secrets))', 'regex(exec web1|(?m:x))', 'regex((-i)? exec)', 'regex(^(-i)? create token)',
    'regex((x )?exec web1)', 'regex(get (secrets){01})', 'regex((x){01}exec web1)', 'regex(get secrets_x.*)', 'regex(get .*,secrets)',
    'regex(exec\\sx exec)', 'regex(exec ?x exec)', 'regex(exec( -i)? ?x exec)', 'regex(exec {1}web1)',
    `regex(${'e'.repeat(20000)}\\.|exec web1)`,
  ];
  const commands = [
    [['get', 'secrets'], 'secrets'], [['get', 'secrets', '-n', 'x'], 'secrets'], [['get', 'secrets', '-n', 'shop'], 'secrets'],
    [['get', '-A', 'secrets'], 'secrets'], [['get', 'pods,secrets'], 'secrets'], [['get', 'secret/db'], 'secrets'],
    [['describe', 'secret'], 'secrets'], [['get', 'secrets', 'x'], 'secrets'], [['get', 'Secrets'], 'secrets'],
    [['exec', 'web1', '--', 'ls'], 'exec'], [['exec', '-i', 'web1', '--', 'ls'], 'exec'], [['exec', 'web1'], 'exec'], [['exec'], 'exec'],
    [['cp', 'web1:/a', 'b'], 'exec'], [['attach', 'web1'], 'attach'], [['attach', '-i', 'web1'], 'attach'], [['attach', 'x'], 'attach'],
    [['port-forward', '8080'], 'portforward'], [['port-forward', 'web1', '8080'], 'portforward'],
    [['create', 'token', 'sa'], 'token'], [['create', 'token'], 'token'], [['create', 'token', 'x'], 'token'],
    [['exec', 'x', 'exec'], 'exec'],
  ];
  let allowed = 0;
  let open = 0;
  for (const rule of rules) {
    const warned = warnOf([rule]).length > 0;
    for (const [args, key] of commands) {
      if (!allowedBy([rule], args)) continue;
      allowed += 1;
      assert.ok(opens(rule, key) || warned, `${rule} allows ${args.join(' ')}, but the lock keeps ${key} closed and there is no warning`);
    }
    for (const key of Object.keys(PATHS)) {
      if (!opens(rule, key)) continue;
      open += 1;
      assert.ok(commands.some(([args, k]) => k === key && allowedBy([rule], args)), `${rule} opens ${key}, but allows no command of it`);
    }
  }
  assert.ok(allowed > 40 && open > 20, `${allowed} allowed, ${open} open`);
});

caseTest('the lock reads a word in a group with flags or a name, as the gate names it', () => {
  for (const [rule, args, key] of [
    ['regex((?i:exec) web1)', ['exec', 'web1'], 'exec'],
    ['regex((?-i:exec) web1)', ['exec', 'web1'], 'exec'],
    ['regex((?<v>exec) web1)', ['exec', 'web1'], 'exec'],
    ['regex(get (?i:secrets))', ['get', 'secrets'], 'secrets'],
  ]) {
    assert.equal(allowedBy([rule], args), true, rule);
    assert.equal(opens(rule, key), true, rule);
    assert.deepEqual(warnOf([rule]), [], rule);
  }
  // The "names" warning reads such a group too.
  assert.deepEqual(warnOf(['regex(get pods (?i:exec))', 'regex(get pods (?<v>attach))']), [`allow[0]: ${V('exec')}`, `allow[1]: ${V('attach')}`]);
  // The lock does not read a group with a count; the gate names its word, so the rule is told.
  assert.equal(allowedBy(['regex(get (secrets){01})'], ['get', 'secrets']), true);
  assert.equal(opens('regex(get (secrets){01})', 'secrets'), false);
  assert.deepEqual(warnOf(['regex(get (secrets){01})']), [`allow[0]: ${S('secrets')}`]);
});

test('the lock opens nothing for a pattern that names nothing, or for a first word that never comes first', () => {
  // A group with the flag m in another alternative: the gate names nothing in the whole pattern.
  assert.equal(allowedBy(['regex(exec web1|(?m:x))'], ['exec', 'web1']), false);
  assert.equal(opens('regex(exec web1|(?m:x))', 'exec'), false);
  // A group that may be missing at the start, then a space: a match starts with the group or with the space.
  assert.equal(opens('regex((-i)? exec)', 'exec'), false);
  assert.equal(opens('regex(^(-i)? create token)', 'token'), false);
  assert.equal(allowedBy(['regex(^(-i)? create token)'], ['create', 'token']), false);
  // {01} is once, not "may be missing": the word after the group never comes first.
  assert.equal(opens('regex((x){01}exec web1)', 'exec'), false);
  assert.equal(allowedBy(['regex((x){01}exec web1)'], ['exec', 'web1']), false);
  // Without a space after the group, the word after it may come first.
  assert.equal(allowedBy(['regex((x )?exec web1)'], ['exec', 'web1']), true);
  assert.equal(opens('regex((x )?exec web1)', 'exec'), true);
});

test('the "holds" warning reads a word only where it stands apart from plain characters', () => {
  for (const rule of [
    'regex(get secrets_x.*)', 'regex(get secrets:x.*)', String.raw`regex(get secrets\-x.*)`, 'regex(exec_x.*)',
    String.raw`regex(exec\.x.*)`, 'regex(get pods/secrets.*)', 'regex(get x@secrets.*)',
    // \xHH and \uHHHH are the character they write: "_" and "-" join the run.
    String.raw`regex(get secrets\x5fx.*)`, String.raw`regex(get secrets\u002dx.*)`,
  ]) {
    assert.deepEqual(warnOf([rule]), [], rule);
  }
  for (const [rule, word, path] of [
    ['regex(get .*,secrets)', 'secrets', 'secrets'], [String.raw`regex(get secrets\.v1.*)`, 'secrets', 'secrets'],
    ['regex(get (?:secrets).*)', 'secrets', 'secrets'], ['regex(get secrets/.*)', 'secrets', 'secrets'],
    [String.raw`regex(get \w+,secrets)`, 'secrets', 'secrets'], ['regex([a-z]*exec web1)', 'exec', 'exec'],
  ]) {
    assert.deepEqual(warnOf([rule]), [`allow[0]: ${H(word, path)}`], rule);
  }
});

test('the lock drops a word that a space that may be missing, or a \\s, follows, as the gate does not name it there', () => {
  for (const rule of ['regex(exec\\sx exec)', 'regex(exec ?x exec)', 'regex(exec *x exec)', 'regex(exec\\s+x exec)', 'regex(exec {0,1}x exec)']) {
    assert.equal(allowedBy([rule], ['exec', 'x', 'exec']), false, rule);
    assert.equal(opens(rule, 'exec'), false, rule);
  }
  // A space with a count of at least one is a space: the gate names the word before it, and the lock reads it.
  for (const rule of ['regex(exec +web1)', 'regex(exec {1}web1)', 'regex(exec {1,}web1)', 'regex(exec +?web1)']) {
    assert.equal(allowedBy([rule], ['exec', 'web1']), true, rule);
    assert.equal(opens(rule, 'exec'), true, rule);
  }
  // A group that may be missing between them changes nothing.
  assert.equal(allowedBy(['regex(exec( -i)? ?x exec)'], ['exec', 'x', 'exec']), false);
  assert.equal(opens('regex(exec( -i)? ?x exec)', 'exec'), false);
});

test('the "holds" warning asks the whole pattern, and an empty alternative holds nothing', () => {
  // token is written alone in the first alternative, so a command can get it named: no "holds" warning, although the
  // second alternative holds it next to \S*; the words after "--" of run are a command for a container.
  assert.deepEqual(warnOf([String.raw`regex(run x -- create token|create token\S*)`]), []);
  assert.equal(opens(String.raw`regex(run x -- create token|create token\S*)`, 'token'), false);
  assert.deepEqual(warnOf(['regex(get pods|)', 'regex(( -i)?)']), []);
});

test('a pattern in which the gate names nothing gets no "holds" warning, whose advice would not help', () => {
  for (const rule of ['regex(exec web1|(?m:x))', 'regex(exec web1|(?im:x))', 'regex(exec(?= ).*)', 'regex(exec\\b.*)', 'regex((exec) \\1)', 'regex(get secrets.*|(?m:x))']) {
    assert.deepEqual(warnOf([rule]), [], rule);
    assert.equal(rejectPaths([rule]), REJECT_PATHS, rule);
  }
  // The same pattern without that part gets it.
  assert.deepEqual(warnOf(['regex(get secrets.*)']), [`allow[0]: ${H('secrets', 'secrets')}`]);
});

test('the lock reads no word that the count of the naming cannot reach in the whole pattern', () => {
  // The first part uses up the count of namedInPattern for the whole pattern, so the gate names nothing in the second.
  const rule = `regex(${'a'.repeat(100000)}|exec web1)`;
  assert.equal(allowedBy([rule], ['exec', 'web1']), false);
  assert.equal(opens(rule, 'exec'), false);
  assert.deepEqual(warnOf([rule]), [`allow[0]: ${TL('exec')}`]);
  assert.equal(opens('regex(a|exec web1)', 'exec'), true);
});

const TL = (path) => `this rule is too long for ksproxy to read for the proxy lock, so the proxy keeps ${path} closed; if a command of this rule needs ${path}, write that command in a shorter rule of its own`;

test('when the count of namedInPattern runs out, the lock stays shut and the rule is told', () => {
  // The first part, with an escape, makes namedInPattern try each "e" and run out before the second part; the gate,
  // which reads only the part that matches, still names exec there.
  const long = String.raw`${'e'.repeat(20000)}\.`;
  const rule = `regex(${long}|exec web1)`;
  assert.equal(allowedBy([rule], ['exec', 'web1']), true);
  assert.equal(opens(rule, 'exec'), false);
  assert.deepEqual(warnOf([rule]), [`allow[0]: ${TL('exec')}`]);
  // A word the lock would not read, but that the "names" warning would name: told the same way, not as "names".
  assert.deepEqual(warnOf([`regex(${long}|(exec){1} web1)`]), [`allow[0]: ${TL('exec')}`]);
  // Only a word whose first letter the first part holds many times is not known: create here, not token.
  assert.equal(opens(`regex(${long}|create token sa)`, 'token'), true);
  const longC = String.raw`${'c'.repeat(20000)}\.`;
  assert.equal(opens(`regex(${longC}|create token sa)`, 'token'), false);
  assert.deepEqual(warnOf([`regex(${longC}|create token sa)`]), [`allow[0]: ${TL('tokens')}`]);
  // After "--" of exec the words are a command for a container: the lock reads nothing there, so a word of it that is
  // not known gives no warning.
  const longS = String.raw`${'s'.repeat(20000)}\.`;
  assert.equal(opens(`regex(exec ${longS}|exec x -- secret/db)`, 'exec'), true);
  assert.deepEqual(warnOf([`regex(exec ${longS}|exec x -- secret/db)`]), []);
  // "holds" is not given when it is not known that no command names the word.
  assert.deepEqual(warnOf([`regex(${long}|.*exec web1)`]), []);
  // A path that the rule opens for sure gets no warning.
  assert.deepEqual(warnOf([`regex(get secrets|${long}|exec web1)`]), [`allow[0]: ${TL('exec')}`]);
  assert.equal(opens(`regex(get secrets|${long}|exec web1)`, 'secrets'), true);
});

test('the lock stops at a piece with ":" or "@" only when it is not plain text', () => {
  // The flag word with "=" takes no value, so secrets is the resource; the reading must pass the flag word.
  for (const rule of ['regex(get -l=a:b secrets)', 'regex(get -l=a@b secrets)']) {
    assert.equal(allowedBy([rule], ['get', rule.slice(10, -9), 'secrets']), true, rule);
    assert.equal(opens(rule, 'secrets'), true, rule);
  }
  // kustomize without a folder runs only under a rule that writes the command whole.
  assert.equal(allowedBy(['regex(kustomize -o=a:b)'], ['kustomize', '-o=a:b']), true);
  assert.equal(allowedBy(['regex(kustomize -o=a@b)'], ['kustomize', '-o=a@b']), true);
});

test('the lock keeps a word only where its own part of the pattern can name it', () => {
  // secrets is named in the second part, but not in the first, where a group may be missing before "y".
  const rule = 'regex(get secrets( x)*y|get configmap secrets)';
  assert.equal(allowedBy([rule], ['get', 'secrets', 'xy']), false);
  assert.equal(opens(rule, 'secrets'), false);
  assert.deepEqual(warnOf([rule]), [`allow[0]: ${S('secrets')}`]);
});

test('a group with a count of once is a piece of the pattern, whose words the "holds" warning reads', () => {
  assert.equal(decide(['regex(get (secrets){01}.*)'], ['get', 'secrets']).short, 'secret resource');
  assert.deepEqual(warnOf(['regex(get (secrets){01}.*)']), [`allow[0]: ${H('secrets', 'secrets')}`]);
});

test('kustomize without a folder: an alternative is whole only with plain spaces and plain pieces', () => {
  // The first alternative allows the words; the second is not whole: a word glued to a group, a space that may be
  // missing. So kustomize would build the working folder, and it is refused.
  for (const rule of ['regex(kustomize .*|kustomize a(-n))', 'regex(kustomize .*|kustomize ?-n)']) {
    assert.equal(decide([rule], ['kustomize', '-n']).short, 'kustomize: no folder', rule);
  }
  assert.equal(allowedBy(['regex(kustomize .*|kustomize -n)'], ['kustomize', '-n']), true);
});

test('a class inside a group does not end the group for the lock', () => {
  assert.equal(allowedBy(['regex(exec( [)])? web1)'], ['exec', 'web1']), true);
  assert.equal(opens('regex(exec( [)])? web1)', 'exec'), true);
});

test('the secrets path opens only for a verb that reads a resource type, never for a pod name or a container command', () => {
  for (const rule of [
    'exec * -- cat secrets/db.yaml', 'exec * -- ls secrets/', 'exec secrets -- ls', 'exec secrets', 'regex(exec secrets)', 'logs secrets',
    'attach secrets', 'port-forward secrets 8080', 'cp secrets web1:/x', 'run secret --image=x', 'debug secrets', 'top pod secrets',
    String.raw`regex(exec \S+ -- cat secrets/db\.yaml)`, 'regex(logs secret/x)',
  ]) {
    assert.equal(opens(rule, 'secrets'), false, rule);
  }
  for (const rule of ['get secrets', 'delete secret x', 'describe secrets', '* secrets', 'edit secret/db', String.raw`regex(get (pods|secrets) -n \S+)`]) {
    assert.equal(opens(rule, 'secrets'), true, rule);
  }
  // The verb path still opens where the gate allows the command.
  assert.equal(allowedBy(['exec secrets -- ls'], ['exec', 'secrets', '--', 'ls']), true);
  assert.equal(opens('exec secrets -- ls', 'exec'), true);
  // The "names" warning for such a rule is true: secrets is named, not as a resource that a verb reads. The words of a
  // container command give none.
  assert.deepEqual(warnOf(['exec secrets -- ls', 'logs secrets', String.raw`regex(exec \S+ -- cat secrets/db\.yaml)`]), [
    `allow[0]: ${S('secrets')}`, `allow[1]: ${S('secrets')}`,
  ]);
});

test('the lock opens nothing for a rule under which the gate refuses every command of the path', () => {
  for (const [rule, key] of [
    ['exec * -i -- sh', 'exec'], ['get secrets --kubeconfig /x', 'secrets'], ['create token sa --user x', 'token'],
    ['run x --image=y -- cat secret/x', 'attach'], ['port-forward -sx web1 8080', 'portforward'], ['attach -fx web1', 'attach'],
    [String.raw`regex(get secrets --context \S+)`, 'secrets'], ['regex(exec {1}secrets$)', 'exec'], ['regex(port-forward +secret)', 'portforward'],
    [String.raw`regex(run {1}secrets\/x)`, 'attach'], ['regex(exec -i -- sh)', 'exec'],
  ]) {
    assert.equal(opens(rule, key), false, rule);
    // Nothing passes, so the lock warnings have nothing to say.
    assert.deepEqual(warnOf([rule]), [], rule);
  }
  // A wildcard is no proof: cp * /tmp/b refuses its sample cp x /tmp/b, but allows cp web1:/tmp/a /tmp/b.
  assert.equal(allowedBy(['cp * /tmp/b'], ['cp', 'web1:/tmp/a', '/tmp/b']), true);
  assert.equal(opens('cp * /tmp/b', 'exec'), true);
  assert.equal(allowedBy([String.raw`regex(cp \S+ /tmp/b)`], ['cp', 'web1:/tmp/a', '/tmp/b']), true);
  assert.equal(opens(String.raw`regex(cp \S+ /tmp/b)`, 'exec'), true);
  // A group that may be missing is no proof either: its sample leaves the group out.
  assert.equal(opens('regex(exec web1( -c x)?)', 'exec'), true);
  assert.equal(allowedBy([String.raw`regex(get secrets --context \S+)`], ['get', 'secrets', '--context', 'x']), false);
});

test('a lock warning only where no rule of the target opens the path, with a text that is true for a rule that works', () => {
  assert.deepEqual(warnOf(['get configmap secret']), [`allow[0]: ${S('secret')}`]);
  assert.deepEqual(warnOf(['get secrets', 'get configmap secret']), []);
  assert.deepEqual(warnOf(['exec ...', 'logs exec', 'regex(.*exec web1)']), []);
  assert.deepEqual(warnOf(['get pods -n secrets', 'get pods -l app=secrets', 'create sa token', 'run exec --image=x', 'logs cp']), [
    `allow[0]: ${S('secrets')}`, `allow[1]: ${S('app=secrets')}`, `allow[2]: ${T}`, `allow[3]: ${V('exec')}`, `allow[4]: ${V('cp')}`,
  ]);
});

test('the "holds" warning reads a space written as \\x20, \\u0020, [ ] or "\\ "', () => {
  for (const rule of [String.raw`regex(get\x20secrets)`, 'regex(get[ ]secrets)', String.raw`regex(get\ secrets)`, String.raw`regex(get\u0020secrets)`]) {
    assert.equal(allowedBy([rule], ['get', 'secrets']), false, rule);
    assert.deepEqual(warnOf([rule]), [`allow[0]: ${H('secrets', 'secrets')}`], rule);
  }
});

caseTest('a pattern is judged by its samples only where they are all of its commands; else by its reading', () => {
  // Written whole: one character for each class, an exact count, a space with a count (a command has one space
  // between its words), a group that may be missing tried both ways. The gate refuses each sample, so nothing opens.
  for (const [rule, key] of [
    ['regex(cp 8080[ ]sh)', 'exec'], [String.raw`regex(exec {01}[p]ods -o)`, 'exec'], ['regex(run {1}secrets +Sec[r]ets$)', 'attach'],
    ['regex(port-forward +secret( -n x)?)', 'portforward'], ['regex(get secrets --context (x|y))', 'secrets'],
  ]) {
    assert.equal(opens(rule, key), false, rule);
  }
  // Not written whole: a wildcard, a class of more than one character, an open count, or a group that ignores case.
  // A refusal that a rule could lift proves nothing there, and the reading decides.
  for (const [rule, key, args] of [
    [String.raw`regex(get secrets -[a-z] \S+)`, 'secrets', ['get', 'secrets', '-n', 'shop']],
    [String.raw`regex(get (secrets|pods) -o \S+)`, 'secrets', ['get', 'secrets', '-o', 'json']],
    ['regex(get secrets( -o json)?)', 'secrets', ['get', 'secrets', '-o', 'json']],
    ['regex(exec (?i:-i) web1)', 'exec', ['exec', '-i', 'web1']],
    ['regex(exec web1 -c x(-y)*)', 'exec', ['exec', 'web1', '-c', 'x-y']],
  ]) {
    assert.equal(opens(rule, key), true, rule);
    assert.equal(allowedBy([rule], args), true, rule);
  }
  // A refusal of a sample that another count, character or way through a group lifts.
  for (const [rule, args] of [
    ['regex(cp web1(:)* /tmp/b)', ['cp', 'web1:', '/tmp/b']], ['regex(cp web1[x:]/a /tmp/b)', ['cp', 'web1:/a', '/tmp/b']],
    ['regex(exec web1 -c( x)? -- ls)', ['exec', 'web1', '-c', 'x', '--', 'ls']],
  ]) {
    assert.equal(opens(rule, 'exec'), true, rule);
    assert.equal(allowedBy([rule], args), true, rule);
  }
  // A pattern that matches no command: its sample is no command either, so it proves nothing, and the reading decides.
  assert.equal(opens('regex(exec web1 ^x)', 'exec'), true);
  // A part left out that the command needs: the sample and the tried words do not match, so they prove nothing.
  for (const [rule, args, key] of [
    [String.raw`regex(^port-forward {1,2}\S* .*)`, ['port-forward', 'web1', 'x'], 'portforward'],
    [String.raw`regex(debug +(ls|attach)*\u0020app=x)`, ['debug', 'ls', 'app=x'], 'attach'],
    ['regex(run (shop|app=x)*)', ['run', 'shop'], 'attach'],
  ]) {
    assert.equal(allowedBy([rule], args), true, rule);
    assert.equal(opens(rule, key), true, rule);
  }
  // A refusal that asks for a field of the target proves nothing: the target may have it.
  assert.equal(opens('get secrets -f /m.yaml', 'secrets'), true);
  // A count of more than 1000, an escape it does not write, or more than 16 samples: the reading decides.
  assert.equal(opens(String.raw`regex(exec web1 -c x{1001})`, 'exec'), true);
  assert.equal(opens(String.raw`regex(exec web1\t)`, 'exec'), true);
  assert.equal(opens('regex(exec (a|b) (a|b) (a|b) (a|b) (a|b) -i)', 'exec'), true);
  assert.equal(opens('regex(exec web1 -c x{,2})', 'exec'), true);
  assert.equal(opens(String.raw`regex(exec web1 -c x[^\s\S])`, 'exec'), true);
  assert.equal(opens('regex(exec (a|b|c|d|e|f|g|h|i|j|k|l|m|n|o|p|q) -i)', 'exec'), true);
  // A sample that holds no command with the words of the reading: the reading decides.
  // A space written "\ " splits the sample as a command has it: exec web1 x passes, and exec opens.
  assert.equal(allowedBy([String.raw`regex(exec web1\ x)`], ['exec', 'web1', 'x']), true);
  assert.equal(opens(String.raw`regex(exec web1\ x)`, 'exec'), true);
  // \* is the word *, a count with a most, and an escaped "]" in a class are written as the gate reads them.
  assert.equal(opens(String.raw`regex(exec \* -- ls)`, 'exec'), true);
  assert.equal(allowedBy([String.raw`regex(exec \* -- ls)`], ['exec', '*', '--', 'ls']), true);
  assert.equal(opens(String.raw`regex(exec web1 -c x{1,2} -s y)`, 'exec'), false);
  assert.equal(opens(String.raw`regex(exec web1 -c [\]] -s y)`, 'exec'), false);
});

test('a refusal proves the lock shut only when it falls on words the pattern writes, not on a character it chose', () => {
  for (const [rule, args] of [
    ['regex(get secrets -[sw])', ['get', 'secrets', '-w']], ['regex(get secrets -[ws])', ['get', 'secrets', '-w']],
    ['regex(get secrets -[Aws])', ['get', 'secrets', '-A']], ['regex(get secrets -[As]+)', ['get', 'secrets', '-A']],
    ['regex(get secrets [-][s-w])', ['get', 'secrets', '-w']], [String.raw`regex(get secrets -\S)`, ['get', 'secrets', '-A']],
    ['get secrets *', ['get', 'secrets', 'x']],
  ]) {
    assert.equal(allowedBy([rule], args), true, rule);
    assert.equal(opens(rule, 'secrets'), true, rule);
  }
  // A refusal on written words still proves it, also with an open part elsewhere.
  for (const [rule, key] of [['exec * -i -- sh', 'exec'], [String.raw`regex(get secrets --context \S+)`, 'secrets']]) {
    assert.equal(opens(rule, key), false, rule);
  }
});

test('the words of a container command are dropped in their own part of the pattern only', () => {
  for (const [rule, args, key] of [
    ['regex(exec web1 -- ls|(get){1} secrets)', ['get', 'secrets'], 'secrets'],
    ['regex(exec web1 -- ls|(?:port-forward){1} web1 8080)', ['port-forward', 'web1', '8080'], 'portforward'],
    ['regex(run x -- sh|(?:create){1} token sa)', ['create', 'token', 'sa'], 'token'],
  ]) {
    assert.equal(allowedBy([rule], args), true, rule);
    assert.equal(opens(rule, key), false, rule);
    assert.equal(warnOf([rule]).length, 1, rule);
  }
});

test('a sample that the naming could not read for its count or time proves nothing', () => {
  const rule = `regex(exec web1(?:${'a x'.repeat(12000)})?)`;
  // The gate names nothing in it on this command, so it refuses exec web1, as too slow (or too long or too open): no proof
  // that the rule allows no exec, and the reading decides.
  const decision = kubernetesKind.decide({ manifestRoots: [], allow: [rule] }, ['exec', 'web1']);
  assert.equal(decision.allowed, false);
  assert.match(decision.reason, /too long or too open|too slow/);
  assert.equal(opens(rule, 'exec'), true);
  // 60 written words: the naming of one decision runs out of its count, so the gate names nothing and refuses the
  // sample (exec, or the secret word, is not named). The sample is written whole, but the refusal proves nothing.
  const words = Array.from({ length: 60 }, (_, k) => `w${k}`);
  for (const [long, args, key] of [
    [`regex(exec web1 -- ${words.join(' ')})`, ['exec', 'web1', '--', ...words], 'exec'],
    [`regex(get secrets ${words.join(' ')})`, ['get', 'secrets', ...words], 'secrets'],
  ]) {
    const refused = steady(() => kubernetesKind.decide({ manifestRoots: [], allow: [long] }, args));
    assert.match(refused.reason, /too long or too open to name its words/);
    assert.equal(opens(long, key), true);
  }
});

test('the breaks that a sample hides: a space at the start, and the words that ... of a word rule lets stand', () => {
  // A pattern that the samples cannot write is judged by its reading, and a space at its start ends the reading.
  assert.equal(opens('regex( exec web1 x{,2})', 'exec'), false);
  // get secrets -o is refused, but ... lets a word stand after it: get secrets -o json passes, and secrets opens.
  assert.equal(allowedBy(['get secrets -o ...'], ['get', 'secrets', '-o']), false);
  assert.equal(allowedBy(['get secrets -o ...'], ['get', 'secrets', '-o', 'json']), true);
  assert.equal(opens('get secrets -o ...', 'secrets'), true);
  // A refusal on written words stays whatever ... adds.
  assert.equal(opens('get secrets --kubeconfig /x ...', 'secrets'), false);
});
