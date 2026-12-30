import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import kubernetesKind from '../src/kinds/kubernetes/index.js';
import { REJECT_PATHS, closeCluster, rejectPaths } from '../src/kinds/kubernetes/cluster.js';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import { reviewRoute } from '../src/server/tools.js';
import { agentMdText } from '../src/cli/agent-md.js';
import { steady } from './steady.js';
import { tempDir } from './temp.js';

const one = (entry) => validateInventory({
  kubernetes: [{
    name: 'shop', kubeconfig: '/srv/kube/shop.yaml', proxyPort: 18001, allow: ['get ...'], ...entry,
  }],
}).kubernetes[0];
const fails = (entry, message) => assert.throws(() => one(entry), (err) => {
  assert.ok(err instanceof InventoryError, err.message);
  assert.equal(err.message, message);
  return true;
});
const target = (extra = {}) => ({
  kind: 'kubernetes', name: 'shop', kubeconfig: '/srv/kube/shop.yaml', proxyPort: 18001, tunnel: null, manifestRoots: [], description: '', allow: ['get ...'], ...extra,
});
const decideOnce = (args, extra = {}) => kubernetesKind.decide(target(extra), args);
const decide = (args, extra = {}) => steady(() => decideOnce(args, extra));
const blockedText = (n, rule) => `refused for this target by the rule block[${n}]: ${rule}`;
const isBlocked = (decision, reason) => {
  assert.deepEqual(decision, { allowed: false, blocked: true, reason, short: 'blocked' });
};
const SLOW = 'regex(get .*.*.*.*.*.*.*.*.*.*.*.*x)';
const words = (text) => text.split(' ');

test('block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error', () => {
  assert.deepEqual(one({}).block, []);
  assert.deepEqual(one({ block: [] }).block, []);
  const rules = ['delete ...', 'regex(.*kube-system.*)'];
  const checked = one({ block: rules });
  assert.deepEqual(checked.block, rules);
  assert.notEqual(checked.block, rules);
  fails({ block: 'any' }, 'kubernetes "shop": block: must be a list of rules');
  fails({ block: 'get ...' }, 'kubernetes "shop": block: must be a list of rules');
  fails({ block: [5] }, 'kubernetes "shop": block[0]: a rule must be a string');
  assert.throws(() => one({ block: ['get ...', 'regex(a(b)'] }), /block\[1\]/);
  assert.throws(() => one({ block: [''] }), /block\[0\]/);
});

test('block wins over a matching rule, a rule that names a closed word, "any" and review; the refusal is fixed and never reviewed', () => {
  isBlocked(decide(words('get pods -n shop'), { block: ['get ...'] }), blockedText(0, 'get ...'));
  // A rule that names secrets passes the gate; the block rule still refuses.
  const naming = { allow: ['get secrets ...', 'exec ...'], block: ['get secrets ...', 'exec web1 ...'] };
  assert.equal(decide(words('get secrets -n shop'), { allow: naming.allow }).allowed, true);
  isBlocked(decide(words('get secrets -n shop'), naming), blockedText(0, 'get secrets ...'));
  isBlocked(decide(words('exec web1 -- ls'), naming), blockedText(1, 'exec web1 ...'));
  // "any": delete ... blocks every delete.
  for (const command of ['delete pod web1', 'delete pod web1 -n shop', 'delete -n shop pod web1', 'delete --all pods', 'delete ns shop', 'delete']) {
    isBlocked(decide(words(command), { allow: 'any', block: ['delete ...'] }), blockedText(0, 'delete ...'));
  }
  assert.equal(decide(words('get pods'), { allow: 'any', block: ['delete ...'] }).allowed, true);
  // review: no unmatched, so no reviewer.
  const unreviewed = decide(words('get nodes'), { allow: ['get pods'], review: true });
  assert.equal(unreviewed.unmatched, true);
  assert.deepEqual(reviewRoute('kubernetes', unreviewed, true), { argv: ['get', 'nodes'] });
  const blocked = decide(words('get nodes'), { allow: ['get pods'], review: true, block: ['get nodes'] });
  isBlocked(blocked, blockedText(0, 'get nodes'));
  assert.equal(reviewRoute('kubernetes', blocked, true), null);
  assert.equal(blocked.argv, undefined);
});

test('block is tried after the shape of the arguments and before the gate and the rules', () => {
  const wide = { allow: 'any', block: ['regex(.*)'] };
  // The shape is judged first, with its own text.
  for (const args of [[], [''], ['get', 5], ['get\nx'], 'get pods']) {
    const decision = decide(args, wide);
    assert.equal(decision.blocked, undefined, JSON.stringify(args));
    assert.equal(decision.short, 'invalid arguments');
  }
  // Every other command, also one that the gate refuses for good, gets the block text.
  for (const command of ['config view', '-n shop get pods', 'get pods --kubeconfig /x', 'get pods --server http://192.0.2.7', 'proxy', 'get pods -ojson']) {
    isBlocked(decide(words(command), wide), blockedText(0, 'regex(.*)'));
  }
  // The gate text without the block list, for the same commands.
  assert.equal(decide(words('config view'), { allow: 'any' }).short, 'verb "config" refused');
});

test('only narrower (a): no block, a missing block and [] decide the same, for every command of the table', () => {
  const commands = [
    'get pods', 'get pods -n shop', 'get secrets', 'get secret db', 'get pods,secrets', 'delete pod web1', 'exec web1 -- ls', 'config view',
    '-n shop get pods', 'get pods -o yaml', 'get pods -ojson', 'apply -f /tmp/a.yaml', 'logs web1 --tail 5', 'proxy', 'get --raw /api/v1/secrets',
    'get pods --kubeconfig /x', 'create token web', 'rollout restart deployment web', 'port-forward web1 8080', 'cp web1:/a /tmp/b',
  ].map(words);
  const targets = [
    {}, { allow: 'any' }, { allow: [] }, { allow: ['get secrets ...', 'exec ...', 'create token *', 'cp ...'] }, { review: true },
    { allow: ['regex(.*)'], review: true }, { allow: ['...'] }, { allow: ['get ...', 'delete ...', 'rollout ...', 'logs ...', 'proxy', 'port-forward ...'] },
  ];
  for (const extra of targets) {
    for (const args of commands) {
      const base = decide(args, extra);
      assert.deepEqual(decide(args, { ...extra, block: [] }), base, JSON.stringify([extra, args]));
      assert.deepEqual(steady(() => kubernetesKind.decide({ ...target(extra), block: undefined }, args)), base);
    }
  }
});

test('only narrower (b): with block, a command is refused with the block text, or decided exactly as without the field', () => {
  const commands = [
    'get pods', 'get pods -n shop', 'get -n shop pods', 'get secrets -n shop', 'get secret db', 'get pods,secrets', 'delete pod web1', 'delete pod web1 -n kube-system',
    'exec web1 -- ls', 'exec web1 -n shop -- rm -rf /', 'config view', '-n shop get pods', 'get pods -o yaml', 'apply -f /tmp/a.yaml', 'logs web1 --tail 5',
    'get --raw /api/v1/secrets', 'get pods --kubeconfig /x', 'create token web', 'rollout restart deployment web', 'cp web1:/a /tmp/b', 'get all -A',
  ].map(words);
  const lists = [
    ['get secrets ...'], ['delete ...'], ['regex(.*kube-system.*)'], ['exec ...', 'cp ...'], ['get pods'], ['regex(.*secret.*)'], ['nothing'], ['get *'], ['...'],
    ['regex(get pods( -n shop)?)', 'config ...'], ['regex(.*)'],
  ];
  let blockedCount = 0;
  let sameCount = 0;
  const extras = [
    { allow: 'any' }, { allow: ['...', 'get secrets ...', 'exec ...', 'cp *:/a /tmp/b', 'create token *'], manifestRoots: ['/srv/m'] }, { allow: ['get ...', 'logs ...'], review: true },
  ];
  for (const extra of extras) {
    for (const block of lists) {
      for (const args of commands) {
        const base = decide(args, extra);
        const got = decide(args, { ...extra, block });
        if (got.blocked === true) {
          blockedCount += 1;
          assert.equal(got.allowed, false);
          assert.equal(got.short, 'blocked');
          assert.equal(got.unmatched, undefined);
          assert.equal(got.argv, undefined);
          assert.match(got.reason, /^refused for this target by the rule block\[\d+\]: /);
        } else {
          sameCount += 1;
          assert.deepEqual(got, base, JSON.stringify([extra, block, args]));
        }
      }
    }
  }
  assert.ok(blockedCount > 100 && sameCount > 100, `${blockedCount} blocked, ${sameCount} the same`);
});

test('block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named', () => {
  const refused = decide(words('get nodes'), { allow: ['get pods'], block: ['get secrets ...'] });
  assert.equal(refused.allowed, false);
  assert.equal(refused.unmatched, true);
  isBlocked(decide(words('delete pod web1'), { allow: 'any', block: ['get *', 'delete pod *', 'regex(delete.*)'] }), blockedText(1, 'delete pod *'));
  isBlocked(decide(words('delete pod web1'), { allow: 'any', block: ['get *', 'regex(delete.*)'] }), blockedText(1, 'regex(delete.*)'));
});

test('a slow regex block rule counts as matching, with the text that says why; a long command is blocked by a regex rule', () => {
  const slowArgs = ['get', 'a'.repeat(60) + 'y'];
  const slow = decideOnce(slowArgs, { allow: 'any', block: [SLOW] });
  isBlocked(slow, `refused for this target: the rule block[0] "${SLOW}" timed out after 100 milliseconds on this command, so it counts as matching`);
  assert.equal(decide(['get', 'pods'], { allow: 'any', block: [SLOW] }).allowed, true);
  const long = decide(['get', 'x'.repeat(1200)], { allow: 'any', block: ['regex(delete .*)'] });
  isBlocked(long, 'refused for this target: the command is longer than 1000 characters, so the rule block[0] "regex(delete .*)" counts as matching');
  assert.equal(decide(['get', 'x'.repeat(1200)], { allow: 'any', block: ['delete ...'] }).allowed, true);
});

test('what a block rule sees: every word, flags and the container command after -- included, in the order written', () => {
  const rw = { allow: ['exec ...', 'get ...', 'delete ...', 'logs ...'] };
  const under = (block, command) => decide(words(command), { ...rw, block });
  isBlocked(under(['exec ...'], 'exec web1 -- sh -c ls'), blockedText(0, 'exec ...'));
  // The words after -- are in the words, so a word rule on them and a pattern both match.
  isBlocked(under(['exec web1 -- rm ...'], 'exec web1 -- rm -rf /data'), blockedText(0, 'exec web1 -- rm ...'));
  isBlocked(under(['regex(.*rm -rf.*)'], 'exec web1 -- rm -rf /data'), blockedText(0, 'regex(.*rm -rf.*)'));
  // A shell line in one word is one word: the word rule does not see inside it, the pattern does.
  assert.equal(under(['exec web1 -- sh -c ls'], 'exec web1 -- sh -c ls; rm -rf /').allowed, true);
  isBlocked(under(['regex(.*rm -rf.*)'], 'exec web1 -- sh -c rm -rf /'), blockedText(0, 'regex(.*rm -rf.*)'));
  isBlocked(decide(['exec', 'web1', '--', 'sh', '-c', 'ls; rm -rf /'], { ...rw, block: ['regex(.*rm -rf.*)'] }), blockedText(0, 'regex(.*rm -rf.*)'));
  // -n before or after the verb: the words are in the order written, so a rule sees only that order.
  isBlocked(under(['get pods -n shop'], 'get pods -n shop'), blockedText(0, 'get pods -n shop'));
  assert.equal(under(['get pods -n shop'], 'get -n shop pods').allowed, true);
  isBlocked(under(['get -n shop ...'], 'get -n shop pods'), blockedText(0, 'get -n shop ...'));
  assert.equal(under(['get -n shop ...'], 'get pods -n shop').allowed, true);
  isBlocked(under(['regex(.*-n shop.*)'], 'get pods -n shop'), blockedText(0, 'regex(.*-n shop.*)'));
  isBlocked(under(['regex(.*-n shop.*)'], 'get -n shop pods'), blockedText(0, 'regex(.*-n shop.*)'));
});

test('forms a block rule does not see: another spelling of the resource, another place of a flag, a path of --raw', () => {
  const rw = {
    allow: [
      'get secret ...', 'get secrets ...', 'get Secrets ...', 'get secret/db ...', 'get pods,secrets ...', 'get -n shop secrets', 'get -o json secrets',
      'get --raw ...', 'get --raw=/api/v1/secrets', 'get * secrets ...', 'get secrets.v1 ...', 'get -n=shop secrets', 'describe secrets ...',
    ],
  };
  const under = (block, command) => decide(words(command), { ...rw, block });
  const rule = ['get secrets ...'];
  // The plain form is blocked.
  isBlocked(under(rule, 'get secrets -n shop'), blockedText(0, 'get secrets ...'));
  // Every other spelling of the same read goes through, because a rule matches the words as written.
  for (const command of [
    'get secret db', 'get Secrets', 'get secret/db', 'get pods,secrets', 'get -n shop secrets', 'get -o json secrets', 'get --raw /api/v1/namespaces/shop/secrets',
    'get --raw=/api/v1/secrets', 'get x secrets', 'get secrets.v1', 'describe secrets',
  ]) {
    assert.equal(under(rule, command).allowed, true, command);
  }
  // A wider rule sees more of them: the pattern for "this word anywhere" sees all of these, in either flag place.
  const anywhere = ['regex(.*secret.*)'];
  for (const command of [
    'get secret db', 'get secret/db', 'get pods,secrets', 'get -n shop secrets', 'get --raw /api/v1/namespaces/shop/secrets', 'get secrets.v1', 'describe secrets',
  ]) {
    isBlocked(under(anywhere, command), blockedText(0, 'regex(.*secret.*)'));
  }
  // The pattern is case sensitive.
  assert.equal(under(anywhere, 'get Secrets').allowed, true);
  for (const command of ['get Secrets', 'get SECRETS', 'get seCrets']) {
    isBlocked(under(['regex(.*[Ss][Ee][Cc][Rr][Ee][Tt].*)'], command), blockedText(0, 'regex(.*[Ss][Ee][Cc][Rr][Ee][Tt].*)'));
  }
  // -n NAME against --namespace=NAME, a short flag against a long one.
  const flags = { allow: ['get ...'] };
  isBlocked(decide(words('get pods -n kube-system'), { ...flags, block: ['get pods -n kube-system'] }), blockedText(0, 'get pods -n kube-system'));
  // -n=NAME is allowed by get ... and not seen by the rule; -nNAME is refused by the gate, not by the block list.
  assert.equal(decide(words('get pods -n=kube-system'), { ...flags, block: ['get pods -n kube-system'] }).allowed, true);
  const glued = decide(words('get pods -nkube-system'), { ...flags, block: ['get pods -n kube-system'] });
  assert.deepEqual([glued.allowed, glued.blocked, glued.short], [false, undefined, 'combined short flags']);
  isBlocked(decide(words('get pods -n=kube-system'), { ...flags, block: ['regex(.*kube-system.*)'] }), blockedText(0, 'regex(.*kube-system.*)'));
  // A short name of a resource: kubectl takes the name ns for namespace and po for pod, the rule must write the form used.
  assert.equal(decide(words('delete ns kube-system'), { allow: 'any', block: ['delete namespace ...'] }).allowed, true);
  assert.equal(decide(words('delete po web1'), { allow: 'any', block: ['delete pod *'] }).allowed, true);
  isBlocked(decide(words('delete namespace kube-system'), { allow: 'any', block: ['delete namespace ...'] }), blockedText(0, 'delete namespace ...'));
  isBlocked(decide(words('delete ns kube-system'), { allow: 'any', block: ['delete ns ...', 'delete namespace ...'] }), blockedText(0, 'delete ns ...'));
  isBlocked(decide(words('delete po web1'), { allow: 'any', block: ['regex(delete (po|pod|pods) .*)'] }), blockedText(0, 'regex(delete (po|pod|pods) .*)'));
  assert.equal(decide(words('get pods --namespace=kube-system'), { ...flags, block: ['get pods -n kube-system'] }).allowed, true);
  assert.equal(decide(words('get pods --namespace kube-system'), { ...flags, block: ['get pods -n kube-system'] }).allowed, true);
  assert.equal(decide(words('get pods -A'), { ...flags, block: ['regex(.*kube-system.*)'] }).allowed, true);
  isBlocked(decide(words('get pods --namespace=kube-system'), { ...flags, block: ['regex(.*kube-system.*)'] }), blockedText(0, 'regex(.*kube-system.*)'));
  // The namespace of the context of the kubeconfig is not in the words.
  assert.equal(decide(words('get pods'), { ...flags, block: ['regex(.*kube-system.*)'] }).allowed, true);
});

test('forms that neither block nor allow sees: an empty word, a word with a space, letter case, a star and a flag', () => {
  // The shape judges an empty word and a control character first.
  assert.equal(decide(['get', '', 'secrets'], { allow: 'any', block: ['regex(.*secrets.*)'] }).short, 'invalid arguments');
  // A word with a space at its start or end, or one word that holds a space.
  const rw = { allow: ['...'] };
  const spaced = decide(['get', ' secrets'], { ...rw, block: ['get secrets ...'] });
  assert.deepEqual([spaced.allowed, spaced.blocked, spaced.short], [false, undefined, 'secret resource']);
  assert.equal(decide(['get', ' pods'], { ...rw, block: ['get pods ...'] }).blocked, undefined);
  assert.equal(decide(['get pods'], { ...rw, block: ['get pods ...'] }).blocked, undefined);
  isBlocked(decide(['get pods'], { ...rw, block: ['regex(get pods.*)'] }), blockedText(0, 'regex(get pods.*)'));
  // A star is one word that does not start with -.
  assert.equal(decide(words('delete namespace --all'), { allow: 'any', block: ['delete namespace *'] }).allowed, true);
  isBlocked(decide(words('delete namespace --all'), { allow: 'any', block: ['delete namespace ...'] }), blockedText(0, 'delete namespace ...'));
  isBlocked(decide(words('delete namespace shop'), { allow: 'any', block: ['delete namespace *'] }), blockedText(0, 'delete namespace *'));
  // Letter case.
  assert.equal(decide(words('get pods -n KUBE-SYSTEM'), { allow: 'any', block: ['regex(.*kube-system.*)'] }).allowed, true);
  // A dot counts one UTF-16 unit.
  assert.equal(decide(['get', '\u{1F600}'], { allow: 'any', block: ['regex(get .)'] }).allowed, true);
  isBlocked(decide(['get', '\u{1F600}'], { allow: 'any', block: ['regex(get ..)'] }), blockedText(0, 'regex(get ..)'));
  // A line break cannot reach a rule: the shape refuses it. A dot of a block rule would match one anyway.
  assert.equal(decide(['get', 'a\nb'], { allow: 'any', block: ['regex(get a.b)'] }).short, 'invalid arguments');
  // A verb that is not first is refused by the gate, after the block list.
  assert.equal(decide(words('-n shop get pods'), { allow: 'any', block: ['get ...'] }).short, 'verb must come first');
});

test('a block rule needs no ending and takes no flag: a rule with a plus sign is an ordinary word rule', () => {
  assert.deepEqual(one({ block: ['get pods +body'] }).block, ['get pods +body']);
});

const warn = (extra) => kubernetesKind.ruleWarnings(target(extra));
const dead = (n, m) => `allow[${n}]: this rule never allows anything: block[${m}] refuses every command it matches`;

test('the warnings: a slow block rule first, then the dead allow rules; none when unsure; none without block', () => {
  assert.deepEqual(warn({ allow: ['get ...', 'logs ...'] }), []);
  assert.deepEqual(warn({ allow: ['get ...', 'logs ...'], block: [] }), []);
  assert.deepEqual(warn({ allow: ['get ...'], block: ['delete ...'] }), []);
  assert.deepEqual(warn({ allow: ['get pods', 'get secrets -n shop', 'delete pod *', 'logs ...'], block: ['get secrets ...', 'delete ...'] }), [dead(1, 0), dead(2, 1)]);
  // The first block rule that covers is named; the same text covers, also a regex rule.
  assert.deepEqual(warn({ allow: ['regex(get .*)', 'get pods'], block: ['regex(get .*)', 'get *', 'get pods'] }), [dead(0, 0), dead(1, 1)]);
  // A star of the block rule covers a word, not a flag or "...".
  assert.deepEqual(warn({ allow: ['delete * -n shop', 'delete --all', 'delete ...'], block: ['delete * ...'] }), [dead(0, 0)]);
  // A regex block rule or a regex allow rule is never judged to cover.
  assert.deepEqual(warn({ allow: ['get pods', 'regex(get pods)'], block: ['regex(get .*)'] }), []);
  assert.deepEqual(warn({ allow: 'any', block: ['get ...'] }), []);
  // The slow rule of the block list comes first, before the allow warnings.
  const slowAllow = target({ allow: [SLOW] });
  const slowWarning = kubernetesKind.ruleWarnings(slowAllow)[0];
  assert.deepEqual(warn({ allow: ['get secrets', 'regex(exec .*.*.*.*.*.*.*.*.*.*.*.*x)'], block: [SLOW, 'get secrets'] }), [
    slowWarning.replace('allow[0]', 'block[0]'),
    kubernetesKind.ruleWarnings(target({ allow: ['regex(exec .*.*.*.*.*.*.*.*.*.*.*.*x)'] }))[0].replace('allow[0]', 'allow[1]'),
    dead(0, 1),
  ]);
});

test('a dead allow rule gives no warning about the proxy lock, and does not hide the warning of a live rule', () => {
  // Alone, this rule opens the secrets path, so it has no lock warning; dead, it opens nothing and warns nothing about the lock.
  assert.deepEqual(warn({ allow: ['get secrets ...'], block: ['get secrets ...'] }), [dead(0, 0)]);
  // A live rule that names secrets in a place that opens nothing: it warns when the dead rule no longer opens the path.
  const live = 'regex(get \\S+ secrets)';
  assert.deepEqual(warn({ allow: ['get secrets ...', live] }), []);
  const text = kubernetesKind.ruleWarnings(target({ allow: [live] }))[0].replace('allow[0]', 'allow[1]');
  assert.deepEqual(warn({ allow: ['get secrets ...', live], block: ['get secrets ...'] }), [text, dead(0, 0)]);
  // A block rule that does not cover leaves the path open and the warning away.
  assert.deepEqual(warn({ allow: ['get secrets ...', live], block: ['get secrets -n shop'] }), []);
});

test('the second lock: a dead allow rule opens no path of the proxy; a rule that a block rule only narrows still does', () => {
  const closed = (allow, block) => rejectPaths(allow, block);
  const pathOf = (name) => REJECT_PATHS.split(',').find((entry) => entry.includes(name));
  assert.equal(closed(['get secrets ...'], undefined), REJECT_PATHS.split(',').filter((p) => p !== pathOf('secrets')).join(','));
  // A regex rule with a negative look-around is not made dead by the same text (a dot of the block copy matches more),
  // so it gets no dead-rule warning; and a pattern with a look-around has no reading, so it opens no path either way.
  const look = 'regex(get secrets (?!-n kube-system).*)';
  assert.deepEqual(warn({ allow: [look], block: [look] }), []);
  assert.equal(closed([look], [look]), REJECT_PATHS);
  assert.equal(closed([look], undefined), REJECT_PATHS);
  assert.equal(closed(['get secrets ...'], []), closed(['get secrets ...']));
  // The rule is dead: the secrets path stays rejected.
  assert.equal(closed(['get secrets ...'], ['get secrets ...']), REJECT_PATHS);
  assert.equal(closed(['get secrets -n shop'], ['get secrets ...']), REJECT_PATHS);
  assert.equal(closed(['exec ...', 'get pods'], ['exec ...']), REJECT_PATHS);
  assert.equal(closed(['create token *'], ['create token ...']), REJECT_PATHS);
  assert.equal(closed(['port-forward ...', 'attach ...'], ['port-forward ...', 'attach ...']), REJECT_PATHS);
  // A live rule still opens its path, next to a dead one.
  assert.equal(closed(['exec ...', 'get secrets ...'], ['exec ...']), REJECT_PATHS.split(',').filter((p) => p !== pathOf('secrets')).join(','));
  // A block rule that does not cover every command of the rule leaves its path open: the proxy cannot tell the commands apart.
  for (const block of [['exec web1 ...'], ['regex(exec .*)'], ['get secrets -n shop'], ['exec'], ['regex(.*)']]) {
    assert.equal(closed(['exec ...'], block), closed(['exec ...']), JSON.stringify(block));
    assert.notEqual(closed(['exec ...'], block), REJECT_PATHS);
  }
  // A regex allow rule is judged dead only by a block rule with the same text; "any" opens nothing, with or without block.
  assert.equal(closed(['regex(exec .*)'], ['regex(exec .*)']), REJECT_PATHS);
  assert.equal(closed(['regex(exec .*)'], ['regex(exec .+)']), closed(['regex(exec .*)']));
  assert.equal(closed('any', ['exec ...']), REJECT_PATHS);
  assert.equal(closed(['exec ...', 5], ['exec ...']), REJECT_PATHS);
  assert.equal(closed(['exec ...'], 'any'), closed(['exec ...']));
});

test('the proxy of a cluster is started with the lock that its block list leaves', async () => {
  const freePort = () => new Promise((resolve) => {
    const server = net.createServer().listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
  const dir = fs.realpathSync(tempDir('ks-kube-block-'));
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
  const lists = [
    [['exec ...', 'get secrets'], ['exec ...', 'get secrets'], false],
    [['exec ...', 'get secrets'], ['exec ...'], true],
  ];
  for (const [allow, block, reconnect] of lists) {
    const opening = {
      kind: 'kubernetes', name: 'lab', kubeconfig, proxyPort: await freePort(), tunnel: null, allow, block,
    };
    const opened = await kubernetesKind.open(opening, { sessionDir: dir, env, reconnect });
    assert.equal(opened.ok, true);
    await closeCluster(opened.extras.handle, env);
  }
  assert.deepEqual(rejectOf(), [`--reject-paths=${REJECT_PATHS}`, `--reject-paths=${rejectPaths(['get secrets'])}`]);
  assert.ok(rejectOf()[1].includes('/exec') && !rejectOf()[1].includes('/secrets'));
});

test('the agent notes: one line after the allowed line for a target with a block list, none without', () => {
  const plain = kubernetesKind.agentSection(target());
  assert.ok(!plain.includes('Block rules'));
  assert.equal(kubernetesKind.agentSection(target({ block: [] })), plain);
  assert.equal(kubernetesKind.agentSection({ ...target(), block: undefined }), plain);
  const notes = kubernetesKind.agentSection(target({ block: ['get secrets ...', 'regex(.*kube-system.*)'] }));
  const lines = notes.split('\n');
  const at = lines.findIndex((line) => line.startsWith('- Allowed commands: '));
  assert.equal(lines[at + 1], '- Block rules: get secrets ...; regex(.*kube-system.*) (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)');
  assert.equal(lines.filter((line) => line.includes('Block rules')).length, 1);
  assert.deepEqual(lines.filter((line) => !line.includes('Block rules')), plain.split('\n'));
});

test('the record carries block only when it is not empty, so the session and list_targets of a target without it are unchanged', () => {
  const handle = { tunnel: null, state: 'up' };
  const record = (extra) => kubernetesKind.record({ target: target(extra), handle }, { env: {}, secretFiles: [], reviewed: false });
  assert.equal('block' in record({}), false);
  assert.equal('block' in record({ block: [] }), false);
  assert.deepEqual(record({ block: ['delete ...'] }).block, ['delete ...']);
  assert.deepEqual(Object.keys(record({ block: ['delete ...'] })), ['kind', 'name', 'description', 'allow', 'block', 'proxyPort', 'manifestRoots', 'tunnel', 'state']);
  const text = agentMdText({ targets: [{ ...record({ block: ['delete ...'] }), state: 'up' }] });
  assert.ok(text.includes('- Block rules: delete ...'));
});

test('the check of a call (forCheck) and the fields of a decision: the block list stays on the target', () => {
  const given = target({ block: ['delete ...'] });
  const { target: checked } = kubernetesKind.forCheck(given, { env: {}, secretFiles: [], secretFilesProblem: false });
  isBlocked(steady(() => kubernetesKind.decide(checked, words('delete pod web1'))), blockedText(0, 'delete ...'));
  // The field warnings judge a rule without the block list, so a rule that a field stops still says so.
  const rule = 'create configmap * --from-file *';
  const without = kubernetesKind.ruleWarnings(target({ allow: [rule] }));
  assert.equal(without.length, 1);
  assert.deepEqual(kubernetesKind.ruleWarnings(target({ allow: [rule], block: ['get ...'] })), without);
  assert.deepEqual(kubernetesKind.ruleWarnings(target({ allow: [rule], block: ['create ...'] })), [...without, dead(0, 0)]);
});

const textOf = (n, what) => `block[${n}]: ${what}`;
const KUBECTL = (n) => textOf(n, 'this rule starts with "kubectl", but the words of a call start with the verb, so it can match only a call whose first argument starts with "kubectl"; the gate refuses an unknown verb unless a rule of allow writes it. Write the verb first, for example delete ...');
const CAPITAL = (n) => textOf(n, 'the first word of this rule has a capital letter, but the verbs of kubectl are in small letters, so it can match only a call whose verb has one; the gate refuses an unknown verb unless a rule of allow writes it. Write the verb in small letters, for example delete ...');
const FLAG = (n) => textOf(n, 'the first word of this rule starts with "-", but the verb must come first, so it can match only a call that starts with a flag, and the gate always refuses such a call. Write the verb first, for example get ... -n shop');
const CONTROL = (n) => textOf(n, 'this pattern needs a control character or a line break, but a call with one in an argument is refused before the block rules, so it matches nothing');

test('a block rule that can only match a call the gate refuses gets a warning: kubectl first, a capital verb, a flag first, a control character', () => {
  const only = (rule) => warn({ allow: ['get ...'], block: [rule] });
  for (const rule of ['kubectl delete ...', 'kubectl', 'kubectl *', 'regex(kubectl delete .*)', 'regex(^kubectl get)', 'regex(kubectl)', 'regex(kubectl .*)', 'regex(kubectl$)']) {
    assert.deepEqual(only(rule), [KUBECTL(0)], rule);
  }
  // A regex rule sees the arguments joined by spaces, so its first argument may hold a space after kubectl.
  isBlocked(decide(['kubectl delete', 'pod'], { allow: 'any', block: ['regex(kubectl delete .*)'] }), blockedText(0, 'regex(kubectl delete .*)'));
  for (const rule of ['DELETE ...', 'Delete *', 'dElete', 'regex(DELETE .*)', 'regex(Delete.*)', 'regex(^GET pods)']) {
    assert.deepEqual(only(rule), [CAPITAL(0)], rule);
  }
  for (const rule of ['-n shop get ...', '--all ...', '-n', 'regex(-n shop.*)', 'regex(^--all x)']) {
    assert.deepEqual(only(rule), [FLAG(0)], rule);
  }
  for (const rule of ['regex(get\\npods)', 'regex(get\\x0apods)', 'regex(a\\tb)', 'regex(\\u0001)', 'regex(get\\rpods .*)', 'regex(get\\u007fx)', 'regex(get \\x85)', 'regex(get\u0001x)']) {
    assert.deepEqual(only(rule), [CONTROL(0)], rule);
  }
  // The index is the index in the block list, and the slow rule comes first.
  assert.deepEqual(warn({ allow: ['get ...'], block: ['delete ...', 'kubectl get', SLOW, '-x ...'] }), [
    kubernetesKind.ruleWarnings(target({ allow: [SLOW] }))[0].replace('allow[0]', 'block[2]'), KUBECTL(1), FLAG(3),
  ]);
});

test('a block rule that can block a call stays silent, also when it looks like a mistake', () => {
  const silent = [
    'delete ...', 'get pods', '* delete', '*', 'delete kubectl', 'get Secrets ...', 'get -n shop ...', 'get --all',
    'regex(kubectl|delete .*)', 'regex(delete .*|Get)', 'regex(.*kubectl.*)', 'regex(.*DELETE.*)', 'regex(.*-n shop.*)', 'regex(kubectl.*)', 'regex(kubectl-x get)',
    'regex(kubectl? get)', 'regex((kubectl) get)', 'regex([Gg]et .*)', 'regex(get\\n?pods)', 'regex(get\\npods|get pods)', 'regex(get (a\\n)?pods)', 'regex(get\\u2028pods)',
    'regex(\\-n shop)', 'regex(.*)', 'regex(get Pods)', 'regex(delete .*kubectl.*)', 'regex(\\x41bc)', 'regex(( kubectl))', 'regex( kubectl get)',
  ];
  for (const rule of silent) {
    const again = warn({ allow: ['get ...'], block: [rule] });
    assert.deepEqual(again.filter((text) => text.startsWith('block[')), [], rule);
  }
  // Some of them do block a command that runs.
  isBlocked(decide(words('delete pod web1'), { allow: 'any', block: ['regex(kubectl|delete .*)'] }), blockedText(0, 'regex(kubectl|delete .*)'));
  isBlocked(decide(words('get x kubectl'), { allow: 'any', block: ['regex(.*kubectl.*)'] }), blockedText(0, 'regex(.*kubectl.*)'));
  isBlocked(decide(words('get -n shop pods'), { allow: 'any', block: ['regex(.*-n shop.*)'] }), blockedText(0, 'regex(.*-n shop.*)'));
  isBlocked(decide(['get', 'x\u2028y'], { allow: 'any', block: ['regex(get x\\u2028y)'] }), blockedText(0, 'regex(get x\\u2028y)'));
  isBlocked(decide(words('delete kubectl'), { allow: 'any', block: ['delete kubectl'] }), blockedText(0, 'delete kubectl'));
  // A rule with the same text in allow is dead, but the warning of the first word is about the block rule only.
  assert.deepEqual(warn({ allow: ['kubectl get'], block: ['kubectl get'] }), [KUBECTL(0), dead(0, 0)]);
  assert.deepEqual(warn({ allow: 'any', block: ['kubectl get'] }), [KUBECTL(0)]);
});

test('no warned block rule blocks a call that the gate allows, unless a rule of allow writes its first word', () => {
  const warned = [
    'kubectl delete ...', 'kubectl', 'DELETE ...', 'Get *', '-n shop get ...', '--all ...', 'regex(kubectl get .*)', 'regex(Delete.*)', 'regex(-n .*)', 'regex(get\\npods)', 'regex(a\\tb)',
  ];
  for (const rule of warned) assert.equal(warn({ allow: ['get ...'], block: [rule] }).length > 0, true, rule);
  const commands = [
    'get pods', 'get pods -n shop', 'get -n shop pods', 'delete pod web1', 'delete namespace --all', 'exec web1 -- ls', 'kubectl get pods', 'DELETE pod web1', 'Get pods',
    '-n shop get pods', '--all x', 'kubectl', 'config view', 'get secrets', 'logs web1 --tail 5', 'apply -f /tmp/a.yaml', 'a b', 'x y z',
  ].map(words).concat([['get', 'a\nb'], ['get', 'a\tb'], ['get', '\u0001'], ['get', '\x7f'], ['get', '\u0085'], ['get', 'a b']]);
  for (const allow of ['any', ['...'], ['get ...', 'delete ...', 'exec ...', 'logs ...', 'get secrets', 'apply -f *'], ['regex(.*)'], ['regex(\\S+ .*)']]) {
    for (const command of commands) {
      const base = decide(command, { allow });
      if (base.allowed !== true) continue;
      const got = decide(command, { allow, block: warned });
      assert.equal(got.blocked, undefined, JSON.stringify([allow, command]));
      assert.deepEqual(got, base);
    }
  }
  // When a rule of allow writes the word, the gate lets the call through, and the block rule does block it: the warning says so.
  const plugin = { allow: ['kubectl ...', 'DELETE ...'] };
  assert.equal(decide(words('kubectl get pods'), plugin).allowed, true);
  assert.equal(decide(words('DELETE pod web1'), plugin).allowed, true);
  isBlocked(decide(words('kubectl get pods'), { ...plugin, block: ['kubectl ...'] }), blockedText(0, 'kubectl ...'));
  isBlocked(decide(words('DELETE pod web1'), { ...plugin, block: ['DELETE ...'] }), blockedText(0, 'DELETE ...'));
  // A flag first and a control character are refused whatever allow holds.
  for (const allow of ['any', ['...'], ['-n ...', 'regex(.*)']]) {
    assert.equal(decide(words('-n shop get pods'), { allow }).allowed, false);
    assert.equal(decide(words('-n shop get pods'), { allow, block: ['-n ...'] }).allowed, false);
    assert.equal(decide(['get', 'a\nb'], { allow }).short, 'invalid arguments');
  }
  assert.equal(decide(words('-n shop get pods'), { allow: ['-n ...'] }).short, 'verb must come first');
});

test('a slow block rule does not make an allow rule with the same number dead: the path of the rule stays open', () => {
  const allow = ['exec ...', 'get pods'];
  const block = [SLOW];
  const slow = kubernetesKind.ruleWarnings(target({ allow: [SLOW] }))[0].replace('allow[0]', 'block[0]');
  assert.deepEqual(warn({ allow, block }), [slow]);
  assert.equal(rejectPaths(allow, block), rejectPaths(allow));
  assert.notEqual(rejectPaths(allow, block), REJECT_PATHS);
  assert.equal(decide(words('exec web1 -- ls'), { allow, block }).allowed, true);
  // A first word that is wrong gets a warning of its own, which is no allow rule either.
  assert.equal(rejectPaths(allow, ['kubectl exec ...']), rejectPaths(allow));
  assert.deepEqual(warn({ allow, block: ['kubectl exec ...'] }), [KUBECTL(0)]);
});
