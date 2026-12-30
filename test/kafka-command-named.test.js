import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import commandKind, { matchNamedFlags } from '../src/kinds/command/index.js';
import { matchNamed } from '../src/rules/allowlist.js';
import kafkaKind from '../src/kinds/kafka/index.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { steady } from './steady.js';
import { tempDir } from './temp.js';

// A word that a rule of a command or kafka target writes out is allowed: it passes the checks of plain characters, of
// a first word with "-", of a repeated fixed option, of the first word of kafka, of its fixed options, paths and
// argument files. A word that a wildcard or an unwritten part of a regex matched is judged as before.

const fakeClient = fileURLToPath(new URL('./fixtures/fake-client.js', import.meta.url));
const fakeKafka = fileURLToPath(new URL('./fixtures/fake-kafka.js', import.meta.url));
const SIX = {
  topics: 'kafka-topics',
  groups: 'kafka-consumer-groups',
  configs: 'kafka-configs',
  acls: 'kafka-acls',
  'log-dirs': 'kafka-log-dirs',
  'broker-api-versions': 'kafka-broker-api-versions',
};
const WRITES_NEEDED = 'set "writes": true on the target';
const NONE = 'no rule of this target names it';

const dirs = [];
after(() => {
  for (const dir of dirs) fs.rmSync(dir, { recursive: true, force: true });
});

function scratch() {
  const dir = fs.realpathSync(tempDir('ks-named-'));
  dirs.push(dir);
  return dir;
}

// A folder of stand-in Kafka clients, each a shell script that runs the fake with its own name.
function makeBin(base, names) {
  const dir = fs.mkdtempSync(path.join(base, 'bin-'));
  for (const name of names) {
    fs.writeFileSync(path.join(dir, name), `#!/bin/sh\nexec '${process.execPath}' '${fakeKafka}' ${name} "$@"\n`, { mode: 0o755 });
  }
  return dir;
}

const refusal = (reason, short, extra = {}) => ({ allowed: false, reason, short, ...extra });
const charRefused = (ch) => refusal(
  `character "${ch}" is refused: this target only accepts plain commands made of letters, digits and _ @ % + = : , . / - (no quotes, pipes, redirects or shell syntax)`,
  `character "${ch}" refused`,
);
const dashRefused = refusal('command must not start with "-"', 'starts with "-"');

// ---------------------------------------------------------------------------------------------------------------- command

const command = (allow, input, args = ['--format', 'text']) => steady(() => commandKind.decide({ args, allow }, input));
const repeated = (word) => refusal(`"${word}" repeats an option the user fixed for this target: ${NONE}`, 'repeats a fixed option');

test('command: a first word with "-" is allowed by a rule that writes it, and refused by every wildcard', () => {
  assert.deepEqual(command(['--version'], '--version'), { allowed: true, rule: '--version', argv: ['--version'] });
  assert.deepEqual(command(['regex(--version|--help)'], '--help'), { allowed: true, rule: 'regex(--version|--help)', argv: ['--help'] });
  for (const rule of ['...', '*', 'regex(.*)', 'regex(\\S+)', 'regex(--\\S+)', 'regex(-.*)', 'regex(( --version)?\\S+)']) {
    assert.deepEqual(command([rule], '--version'), dashRefused, rule);
  }
});

test('command: a word that repeats a fixed option is allowed by a rule that writes it, and refused by every wildcard', () => {
  assert.deepEqual(command(['report --format json'], 'report --format json'), { allowed: true, rule: 'report --format json', argv: ['report', '--format', 'json'] });
  assert.equal(command(['regex(report --format (json|csv))'], 'report --format csv').allowed, true);
  for (const rule of ['report ...', 'report * json', 'regex(report .*)', 'regex(report \\S+ json)', 'regex(report --\\S+ json)', '...']) {
    assert.deepEqual(command([rule], 'report --format json'), repeated('--format'), rule);
  }
  assert.deepEqual(command(['report --format json', 'report ...'], 'report --format json --format csv'), repeated('--format'), 'a word that no rule matched is not named');
});

test('command: a written word may hold any character but a control character; no shell sees it', async () => {
  assert.deepEqual(command(['run a"b $HOME'], 'run a"b $HOME'), { allowed: true, rule: 'run a"b $HOME', argv: ['run', 'a"b', '$HOME'] });
  assert.equal(command(['regex(run \\$\\(id\\))'], 'run $(id)').allowed, true);
  assert.equal(command(['echo é'], 'echo é').allowed, true);
  assert.deepEqual(command(['run *'], 'run a"b'), charRefused('"'));
  assert.deepEqual(command(['run a"b', 'run *'], 'run $x'), charRefused('$'));
  assert.deepEqual(command(['regex(run \\S+)'], 'run $(id)'), charRefused('$'));
  assert.deepEqual(command(['echo $x *'], 'echo $x $x'), charRefused('$'), 'the word that * matched is not named, though the rule writes it elsewhere');
  assert.deepEqual(command(['run a\u0001b'], 'run a\u0001b'), refusal(
    'character U+0001 is refused: this target only accepts plain commands made of letters, digits and _ @ % + = : , . / - (no quotes, pipes, redirects or shell syntax)',
    'character U+0001 refused',
  ));

  const base = scratch();
  const decision = command(['run $(id) ;x |y'], 'run $(id) ;x |y');
  const result = await commandKind.perform({ program: fakeClient, args: ['--format', 'text'], env: {} }, decision, {
    env: { PATH: process.env.PATH, KSPROXY_STATE_DIR: path.join(base, 'st') }, secrets: {}, timeoutMs: 10000, maxBytes: 262144, signal: new AbortController().signal,
  });
  assert.deepEqual(JSON.parse(result.stdout).argv, ['--format', 'text', 'run', '$(id)', ';x', '|y'], 'each word is one argument, without a shell');
});

test('command, never wider: every built-in refusal stays under every wildcard and every unwritten part of a regex', () => {
  const cases = [
    ['usage $x', charRefused('$')], ['usage a*b', charRefused('*')], ['usage ~/x', charRefused('~')],
    ['--help', dashRefused], ['-q usage', dashRefused],
    ['usage --format', repeated('--format')], ['usage -q', repeated('-q')], ['usage x --format y', repeated('--format')],
  ];
  const rules = ['*', '* *', '* * *', '...', 'usage ...', 'usage *', 'usage * *', 'regex(.*)', 'regex(\\S+)', 'regex(usage \\S+)', 'regex(usage( \\S+)*)',
    'regex(\\S+( \\S+)*)', 'regex(usage(?: -q){0}( \\S+)*)', 'regex(usage( --format)?( \\S+)*)'];
  for (const [input, expected] of cases) {
    for (const rule of rules) {
      // A group that was used names its word: usage --format with usage( --format)?( \S+)* is allowed, as below.
      if (input !== 'usage --format' || !rule.includes('( --format)?')) {
        assert.deepEqual(command([rule], input, ['--format', 'text', '-q']), expected, `${input} with ${rule}`);
      }
    }
    if (input !== 'usage --format') assert.deepEqual(command(rules, input, ['--format', 'text', '-q']), expected, `${input} with every rule`);
  }
  for (const rule of rules) assert.equal(command([rule], 'usage --all').unmatched, true, `a flag that no rule writes, with ${rule}`);
  assert.equal(command(['regex(usage( --format)?( \\S+)*)'], 'usage --format', ['--format', 'text', '-q']).allowed, true, 'the group that was used names --format');
});

test('matchNamedFlags: what one rule names, or null; a word with "-" must be named', () => {
  assert.deepEqual(matchNamedFlags(['show', '--long', 'x'], 'show --long *'), [true, true, false]);
  assert.equal(matchNamedFlags(['list', '-r'], 'list ...'), null);
  assert.equal(matchNamedFlags(['list', '-r'], 'list *'), null);
  assert.deepEqual(matchNamedFlags(['list', 'a'], 'list ...'), [true, false]);
  assert.deepEqual(matchNamedFlags(['r', '-x', '5'], 'regex(r (?:-x|-y) \\d+)'), [true, true, false]);
  assert.equal(matchNamedFlags(['r', '-x'], 'regex(r \\S+)'), null);
  assert.equal(matchNamedFlags(['r'], 'regex(s)'), null);
});

// ------------------------------------------------------------------------------------------------------------------ kafka

const programs = Object.fromEntries(Object.entries(SIX).map(([word, name]) => [word, `/opt/kafka/bin/${name}`]));
const target = (extra = {}) => ({
  kind: 'kafka', name: 'k', bootstrap: 'h:1', clientConfig: null, binDir: null, writes: false, allow: [], programs, ...extra,
});
const kafka = (extra, input, env) => steady(() => kafkaKind.decide(target(extra), input, env));
const unknown = (word) => refusal(`unknown kafka command "${word}": the first word is not one of topics, groups, configs, acls, log-dirs, broker-api-versions: ${NONE}`, 'unknown kafka command');
const fixedOption = (word, extra = {}) => refusal(`"${word}" changes the server or the client configuration, or names a file, a configuration or a property; a rule must write the option and its value`, 'fixed option refused', extra);
const valueNeeds = (word) => ({ needs: `write the value of "${word}" in the rule` });
const everyNeeds = (option) => ({ needs: `write every value of "${option}" in the rule` });
// The options that set properties, which take several values; a start of one of them too.
const PROPERTY_OPTIONS = ['consumer-property', 'producer-property', 'command-property', 'property', 'producer-props', 'authorizer-properties', 'formatter-property', 'reader-property'];
const needsFor = (word) => {
  const name = word.toLowerCase().split('=')[0].replace(/^-+/, '');
  return /propert|props/.test(name) || PROPERTY_OPTIONS.some((option) => option.startsWith(name)) ? everyNeeds(word.split('=')[0]) : valueNeeds(word);
};
const pathRefused = (word) => refusal(`"${word}" looks like a path on this machine, a word with a "/" that starts with "/", "~" or "." or holds a ".." part: ${NONE}`, 'path refused');
const argumentFile = (word) => refusal(`"${word}" looks like an argument file, a word that starts with "@": ${NONE}`, 'path refused');
const writesOff = (word, extra = {}) => refusal(`"${word}" is a write flag and writes are off for this target`, 'writes are off', extra);
const notNamedHere = (word) => refusal(`"${word}" is a write flag that the rule does not name where it stands; write it at that place of the rule`, 'write not named here');
const writeRule = (word) => refusal(`"${word}" needs a rule that names it: a wildcard or a reviewer cannot allow a write`, 'write needs a rule');
const CONSUMERS = ['console-consumer', 'get-offsets', 'consumer-perf-test', 'verifiable-consumer', 'console-share-consumer'];
const FIRST_WORD_REASON = 'the first word of a kafka rule is a client name of small letters, digits and "-" that starts with a letter or a digit';
const setByKsproxy = (option, extra = {}) => refusal(`the option ${option} is set by ksproxy for this target and cannot be given`, 'set by ksproxy', extra);
const clientWrites = (word, extra = {}) => refusal(`the client kafka-${word} can change the cluster and writes are off for this target`, 'writes are off', extra);
const one = (entry) => validateInventory({ kafka: [{ name: 'k', bootstrap: 'kafka.internal:9093', ...entry }] }).kafka[0];

test('kafka: an option of the fixed list is allowed by a rule that writes it and its value, and refused by a wildcard', () => {
  const input = 'topics --create --topic orders --config retention.ms=1';
  const written = { writes: true, allow: ['topics --create --topic * --config retention.ms=1'] };
  assert.deepEqual(kafka(written, input), {
    allowed: true, rule: 'topics --create --topic * --config retention.ms=1', argv: ['topics', '--create', '--topic', 'orders', '--config', 'retention.ms=1'],
  });
  assert.deepEqual(kafka({ writes: true, allow: ['topics --create --topic * --config *'] }, input), fixedOption('--config', valueNeeds('--config')), 'round 6: the value must be written too');
  assert.deepEqual(kafka({ writes: true, allow: ['topics --create --topic * ...'] }, input), fixedOption('--config'));
  assert.deepEqual(kafka({ writes: true, allow: ['regex(topics --create --topic \\S+ --\\S+ \\S+)'] }, input), fixedOption('--config'));
  assert.deepEqual(kafka({ writes: true, allow: ['regex(topics --create --topic orders --config retention\\.ms=\\d+)'] }, input), fixedOption('--config', valueNeeds('--config')), 'round 6: the value touches an open part');
  assert.equal(kafka({ writes: true, allow: ['regex(topics --create --topic orders --config (retention\\.ms=1|retention\\.ms=2))'] }, input).allowed, true);
  assert.deepEqual(kafka({ allow: ['topics --list --zookeeper *'] }, 'topics --list --zookeeper x:1'), fixedOption('--zookeeper', valueNeeds('--zookeeper')), 'round 6: as on main');
  assert.equal(kafka({ allow: ['topics --list --zookeeper x:1'] }, 'topics --list --zookeeper x:1').allowed, true);
  assert.deepEqual(kafka({ allow: ['topics --list ...'] }, 'topics --list --zookeeper x:1'), fixedOption('--zookeeper'));
});

test('kafka: a path word and a word with "@" are allowed when a rule writes them', () => {
  assert.equal(kafka({ allow: ['topics --describe --topic x @args'] }, 'topics --describe --topic x @args').allowed, true);
  assert.deepEqual(kafka({ allow: ['topics --describe --topic x *'] }, 'topics --describe --topic x @args'), argumentFile('@args'));
  assert.equal(kafka({ allow: ['regex(topics --list ../x)'] }, 'topics --list ../x').allowed, true);
  assert.deepEqual(kafka({ allow: ['regex(topics --list \\S+)'] }, 'topics --list ../x'), pathRefused('../x'));
  assert.deepEqual(kafka({ allow: ['topics --list *'] }, 'topics --list /etc/x'), pathRefused('/etc/x'));
  assert.deepEqual(kafka({ allow: ['topics --describe --topic a"b'] }, 'topics --describe --topic a"b').allowed, true);
  assert.deepEqual(kafka({ allow: ['topics --describe --topic *'] }, 'topics --describe --topic a"b'), charRefused('"'));
});

test('kafka: a write flag needs writes on and a rule that names it; a word rule stopped by writes gets a warning', () => {
  const rules = ['topics --create --topic *', 'regex(topics --delete --topic \\S+)', 'topics --list'];
  assert.deepEqual(kafka({ allow: rules }, 'topics --create --topic orders'), writesOff('--create', { needs: WRITES_NEEDED }));
  assert.deepEqual(kafka({ allow: rules }, 'topics --delete --topic orders'), writesOff('--delete', { needs: WRITES_NEEDED }));
  assert.deepEqual(kafka({ allow: ['topics ...'] }, 'topics --create --topic orders'), writesOff('--create'), 'a flag that no rule names: no needs');
  assert.equal(kafka({ allow: rules, writes: true }, 'topics --create --topic orders').rule, 'topics --create --topic *');
  assert.deepEqual(kafka({ allow: rules, writes: true }, 'topics --alter --topic orders'), writeRule('--alter'));

  const warned = one({ allow: ['topics --list', 'topics --create --topic *', 'regex(topics --delete --topic .*)', 'groups --reset-offsets --group * --to-latest --execute', 'regex((a+)+)'] });
  assert.deepEqual(kafkaKind.ruleWarnings(warned), [
    'allow[4]: this pattern can be very slow on some inputs',
    `allow[1]: this rule never allows anything: ${WRITES_NEEDED}`,
    `allow[3]: this rule never allows anything: ${WRITES_NEEDED}`,
  ]);
  assert.deepEqual(kafkaKind.ruleWarnings(one({ writes: true, allow: ['topics --create --topic *'] })), []);
  assert.deepEqual(kafkaKind.ruleWarnings(one({ allow: ['* --create', 'topics ... ', 'topics --list --config x', '...'] })), [], 'the rule ... gives an empty sample');
  assert.deepEqual(kafkaKind.ruleWarnings(one({})), []);
});

// A regex rule names a word only where it stands. A write flag is the exception to the flag test of main: a pattern
// that writes it whole in another alternative does not allow it where .* took it.
test('kafka: a write flag that a regex rule writes in another alternative is not named', () => {
  const allow = ['regex(topics --delete --topic logs-old|topics --describe .*)'];
  assert.deepEqual(kafka({ writes: true, allow }, 'topics --describe --topic orders --delete'), notNamedHere('--delete'));
  assert.deepEqual(kafka({ writes: false, allow }, 'topics --describe --topic orders --delete'), writesOff('--delete'), 'with writes off, no needs: no way names it');
  assert.equal(kafka({ writes: true, allow }, 'topics --delete --topic logs-old').allowed, true);
  assert.deepEqual(kafka({ writes: true, allow: ['regex(topics --describe .*)'] }, 'topics --describe --delete'), writeRule('--delete'), 'a flag that the pattern writes nowhere stays unmatched');
});

test('kafka: a first word outside the table runs kafka-WORD when a word rule names it, looked for at the open', async () => {
  const base = scratch();
  const bin = makeBin(base, ['kafka-topics', 'kafka-console-consumer']);
  const env = { PATH: process.env.PATH, KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg') };
  const allow = ['console-consumer --topic * --max-messages *', 'topics --list', 'console-consumer --version', 'dump-log ...', 'regex(console-producer)'];
  const validated = one({ binDir: bin, allow, writes: true });
  const opened = kafkaKind.open(validated, { env });
  assert.equal(opened.ok, true);
  assert.deepEqual(opened.extras.programs, { topics: path.join(bin, 'kafka-topics'), 'console-consumer': path.join(bin, 'kafka-console-consumer') });
  assert.deepEqual(opened.notes, [
    'the client kafka-consumer-groups was not found; calls that need it are refused',
    'the client kafka-configs was not found; calls that need it are refused',
    'the client kafka-acls was not found; calls that need it are refused',
    'the client kafka-log-dirs was not found; calls that need it are refused',
    'the client kafka-broker-api-versions was not found; calls that need it are refused',
    'the client kafka-dump-log was not found; calls that need it are refused',
  ]);
  const record = kafkaKind.record({ target: validated, ...opened.extras }, { reviewed: false });
  assert.equal(record.binDir, bin);
  const input = 'console-consumer --topic orders --max-messages 1';
  const decision = kafkaKind.decide(record, input, env);
  assert.deepEqual(decision, { allowed: true, rule: allow[0], argv: input.split(' ') });
  const result = await kafkaKind.perform(record, decision, {
    env, timeoutMs: 10000, maxBytes: 262144, signal: new AbortController().signal,
  });
  assert.deepEqual(JSON.parse(result.stdout).argv, ['--bootstrap-server', 'kafka.internal:9093', '--topic', 'orders', '--max-messages', '1']);
  assert.equal(JSON.parse(result.stdout).program, 'kafka-console-consumer');
  assert.deepEqual(steady(() => kafkaKind.decide(record, 'dump-log x', env)), refusal('the client kafka-dump-log was not found when this target opened, so "dump-log" cannot be used', 'client not found'));
  for (const rule of ['* --topic * --max-messages *', '* ...', '...', 'regex(.*)', 'regex(\\S+ --topic \\S+ --max-messages \\S+)', 'regex(console-\\S+ .*)']) {
    assert.deepEqual(steady(() => kafkaKind.decide({ ...record, allow: [rule] }, input, env)), unknown('console-consumer'), rule);
  }
  assert.deepEqual(kafkaKind.forCheck(validated, { env }).target.programs, opened.extras.programs);
  const none = one({ binDir: fs.mkdtempSync(path.join(base, 'empty-')), allow });
  assert.equal(kafkaKind.open(none, { env }).ok, false);
  const onlyExtra = one({ binDir: makeBin(base, ['kafka-console-consumer']), allow });
  assert.deepEqual(Object.keys(kafkaKind.open(onlyExtra, { env }).extras.programs), ['console-consumer'], 'one client that a rule names is enough to open');
});

test('kafka: a first word that only a regex rule names is looked for at its first call', async () => {
  const base = scratch();
  const bin = makeBin(base, ['kafka-topics', 'kafka-console-consumer']);
  const env = { PATH: process.env.PATH, KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg') };
  const allow = ['regex(console-consumer --topic orders)', 'regex(dump-log)', 'regex(Dump --x)'];
  const validated = one({ binDir: bin, allow, writes: true });
  const record = kafkaKind.record({ target: validated, ...kafkaKind.open(validated, { env }).extras }, { reviewed: false });
  assert.deepEqual(Object.keys(record.programs), ['topics'], 'not looked for at the open');
  const decision = steady(() => kafkaKind.decide(record, 'console-consumer --topic orders', env));
  assert.equal(decision.allowed, true);
  fs.rmSync(path.join(bin, 'kafka-console-consumer'));
  assert.equal(steady(() => kafkaKind.decide(record, 'console-consumer --topic orders', env)).allowed, true, 'found once, kept for the target');
  fs.writeFileSync(path.join(bin, 'kafka-console-consumer'), `#!/bin/sh\nexec '${process.execPath}' '${fakeKafka}' kafka-console-consumer "$@"\n`, { mode: 0o755 });
  const result = await kafkaKind.perform(record, decision, {
    env, timeoutMs: 10000, maxBytes: 262144, signal: new AbortController().signal,
  });
  assert.equal(JSON.parse(result.stdout).program, 'kafka-console-consumer');
  assert.deepEqual(steady(() => kafkaKind.decide(record, 'dump-log', env)), refusal('the client kafka-dump-log was not found, so "dump-log" cannot be used', 'client not found'));
  assert.deepEqual(steady(() => kafkaKind.decide(record, 'Dump --x', env)), refusal('unknown kafka command "Dump": a first word that a rule names must start with a small letter or a digit and hold only small letters, digits and "-"', 'unknown kafka command', { needs: FIRST_WORD_REASON }));
  const dashed = { ...record, allow: ['regex(--help)', 'regex(-x --list)'] };
  for (const input of ['--help', '-x --list']) {
    const word = input.split(' ')[0];
    assert.deepEqual(steady(() => kafkaKind.decide(dashed, input, env)), refusal(`unknown kafka command "${word}": a first word that a rule names must start with a small letter or a digit and hold only small letters, digits and "-"`, 'unknown kafka command', { needs: FIRST_WORD_REASON }), input);
  }
});

test('kafka: a word rule may start with *, ... or a client word; a regex rule loads whatever its first word', () => {
  for (const rule of ['* --list', '...', 'console-consumer', 'kafka-topics --list', 'regex(Topics --list)', '9x', 'regex(--help)']) {
    assert.deepEqual(one({ allow: [rule] }).allow, [rule], rule);
    assert.deepEqual(kafkaKind.ruleWarnings(one({ allow: [rule], writes: true })), [], rule);
  }
});

test('kafka, never wider: every built-in refusal stays under every wildcard and every unwritten part of a regex', () => {
  const partial = { topics: programs.topics };
  const cases = [
    [{}, 'topics $x', charRefused('$')], [{}, 'topics *', charRefused('*')], [{}, '--list', dashRefused],
    [{}, 'console-consumer x', unknown('console-consumer')], [{}, 'Topics x', unknown('Topics')], [{}, 'constructor x', unknown('constructor')],
    [{}, 'topics x --config retention.ms=1', fixedOption('--config')], [{}, 'topics x --bootstrap-server=a:1', setByKsproxy('--bootstrap-server')], [{}, 'topics x --zookeeper=a:1', fixedOption('--zookeeper=a:1')],
    [{}, 'topics x /etc/passwd', pathRefused('/etc/passwd')], [{}, 'topics x a/../b', pathRefused('a/../b')],
    [{}, 'topics x @args', argumentFile('@args')],
    [{}, 'topics x --delete', writesOff('--delete')], [{}, 'topics x --del', writesOff('--del')],
    [{ writes: true }, 'topics x --delete', writeRule('--delete')],
    [{ programs: partial }, 'groups x', refusal('the client kafka-consumer-groups was not found when this target opened, so "groups" cannot be used', 'client not found')],
  ];
  const rules = ['* *', '* * *', '...', '* ...', 'topics ...', 'topics * *', 'topics * * *', 'groups *', 'regex(.*)', 'regex(\\S+)', 'regex(topics .*)',
    'regex(\\S+( \\S+)*)', 'regex(topics( --config)?( \\S+)*)', 'regex(topics(?: --delete){0}( \\S+)*)', 'regex(groups \\S+)'];
  for (const [extra, input, expected] of cases) {
    for (const rule of rules) {
      assert.deepEqual(kafka({ ...extra, allow: [rule] }, input), expected, `${input} with ${rule}`);
    }
    assert.deepEqual(kafka({ ...extra, allow: rules }, input), expected, `${input} with every rule`);
  }
  for (const rule of rules) assert.equal(kafka({ allow: [rule] }, 'topics --list').unmatched, true, `a flag that no rule writes, with ${rule}`);
});

test('kafka: the notes for the agent say what a rule can open', () => {
  const notes = kafkaKind.agentSection(target({ allow: ['topics --list'] }));
  assert.ok(notes.includes('Any other first word is refused, unless a rule of this target writes it: then it runs the client kafka-WORD.'));
  assert.ok(notes.includes('A word that points at a file on this machine is refused, unless a rule writes that exact word.'));
  assert.ok(notes.includes('A word that a rule writes out may hold other characters, but not a control character.'));
});

// ------------------------------------------------------------------------------------------------- kafka, fix round 1

const withClients = (names) => ({ ...programs, ...Object.fromEntries(names.map((name) => [name, `/opt/kafka/bin/kafka-${name}`])) });

test('kafka: the write flags are for the six clients; every client outside the table needs writes, a consumer too', () => {
  const extra = { writes: true, programs: withClients(['console-consumer', 'get-offsets']), allow: ['console-consumer --topic * --partition *', 'get-offsets --topic * --partitions *'] };
  assert.equal(kafka(extra, 'console-consumer --topic orders --partition 0').allowed, true, 'the write flags of the six do not apply');
  assert.equal(kafka(extra, 'get-offsets --topic orders --partitions 0').allowed, true);
  for (const word of CONSUMERS) {
    const consumer = { programs: withClients([word]), allow: [`${word} --topic *`] };
    assert.deepEqual(kafka(consumer, `${word} --topic orders`), clientWrites(word, { needs: WRITES_NEEDED }), word);
    assert.equal(kafka({ ...consumer, writes: true }, `${word} --topic orders`).allowed, true, word);
  }
  assert.deepEqual(kafkaKind.ruleWarnings(one({ allow: ['console-consumer --topic * --group *'] })), [`allow[0]: this rule never allows anything: ${WRITES_NEEDED}`]);
  assert.deepEqual(kafka({ allow: ['topics --describe --partitions *'] }, 'topics --describe --partitions 0'), writesOff('--partitions', { needs: WRITES_NEEDED }), 'the six keep their write flags');
});

test('kafka: a named client outside the table needs writes, and its word rule gets the warning without them', () => {
  for (const word of ['console-producer', 'delete-records', 'leader-election', 'run-class', 'console-share-consumer', 'constructor']) {
    const extra = { programs: withClients([word]), allow: [`${word} --topic *`] };
    assert.deepEqual(kafka(extra, `${word} --topic orders`), clientWrites(word, { needs: WRITES_NEEDED }), word);
    assert.equal(kafka({ ...extra, writes: true }, `${word} --topic orders`).allowed, true, word);
  }
  assert.deepEqual(kafka({ programs: withClients(['console-producer']), allow: ['regex(console-producer --topic orders)'] }, 'console-producer --topic orders'), clientWrites('console-producer', { needs: WRITES_NEEDED }));
  assert.deepEqual(kafkaKind.ruleWarnings(one({ allow: ['console-producer --topic *', 'console-consumer --topic *', 'topics --list'] })), [
    `allow[0]: this rule never allows anything: ${WRITES_NEEDED}`, `allow[1]: this rule never allows anything: ${WRITES_NEEDED}`,
  ]);
  assert.deepEqual(kafkaKind.ruleWarnings(one({ writes: true, allow: ['console-producer --topic *'] })), []);
});

test('kafka: --bootstrap-server and --command-config are set by ksproxy, in every form, whatever the rules name', () => {
  const extra = { programs: withClients(['console-consumer']), writes: true };
  for (const [input, option] of [
    ['topics --list --bootstrap-server x:1', '--bootstrap-server'], ['topics --list --bootstrap-server=x:1', '--bootstrap-server'],
    ['topics --list --bootstrap x:1', '--bootstrap-server'], ['topics --list --b x:1', '--bootstrap-server'], ['topics --list -bootstrap-server x:1', '--bootstrap-server'],
    ['topics --list --BOOTSTRAP-SERVER x:1', '--bootstrap-server'], ['topics --list --command-config c', '--command-config'],
    ['topics --list --command-c=c', '--command-config'], ['topics --list --co c', '--command-config'], ['console-consumer --topic t --bootstrap-server x:1', '--bootstrap-server'],
  ]) {
    const words = input.split(' ');
    const rule = words.join(' ');
    assert.deepEqual(kafka({ ...extra, allow: [rule] }, input), setByKsproxy(option, { needs: `the option ${option} is set by ksproxy for this target and cannot be given` }), input);
    assert.deepEqual(kafka({ ...extra, allow: [`${words.slice(0, -1).join(' ')} ...`, 'regex(.*)'] }, input).allowed, false, input);
  }
  assert.deepEqual(kafka({ allow: ['topics --list ...'] }, 'topics --list --bootstrap-server x:1'), setByKsproxy('--bootstrap-server'));
  assert.deepEqual(kafkaKind.ruleWarnings(one({ allow: ['topics --list --bootstrap-server *', 'topics --list'] })), [
    'allow[0]: this rule never allows anything: the option --bootstrap-server is set by ksproxy for this target and cannot be given',
  ]);
  assert.equal(kafka({ allow: ['topics --list --consumer.config c'] }, 'topics --list --consumer.config c').allowed, true, 'other options stay openable');
});

test('kafka: a word rule whose first word cannot be a client loads, and gets a warning', () => {
  const rules = ['Topics --list', 'TOPICS', 'consumer_groups --list', 'topics.sh --list', '\\* --list', '--help', '-x', 'topics --list'];
  const target = one({ allow: rules });
  assert.deepEqual(target.allow, rules);
  assert.deepEqual(kafkaKind.ruleWarnings(target), rules.slice(0, -1).map((_, i) => `allow[${i}]: this rule never allows anything: ${FIRST_WORD_REASON}`));
  assert.deepEqual(kafka({ allow: rules }, 'topics --list').allowed, true);
  assert.equal(kafka({ allow: rules }, 'Topics --list').needs, FIRST_WORD_REASON);
  const base = scratch();
  const opened = kafkaKind.open(one({ binDir: makeBin(base, ['kafka-topics']), allow: rules }), { env: { PATH: process.env.PATH, KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg') } });
  assert.deepEqual(opened.notes.filter((note) => /Topics|TOPICS|consumer_groups|topics\.sh|\*|help|-x /.test(note)), [], 'no client is looked for');
});

test('kafka: perform takes the client of the first word only from the target or a new look-up, never from the prototype', async () => {
  const base = scratch();
  const bin = makeBin(base, ['kafka-topics', 'kafka-console-consumer']);
  const empty = fs.mkdtempSync(path.join(base, 'empty-'));
  const env = { PATH: process.env.PATH, KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg') };
  const ctx = {
    env, timeoutMs: 10000, maxBytes: 262144, signal: new AbortController().signal,
  };
  for (const word of ['constructor', 'toString', '__proto__', 'hasOwnProperty']) {
    const result = await kafkaKind.perform(target({ binDir: empty, programs: {} }), { allowed: true, rule: 'r', argv: [word] }, ctx);
    assert.deepEqual(result, {
      exitCode: null, stdout: '', stderr: `could not start the program: the client kafka-${word} was not found`, timedOut: false, truncated: false,
    }, word);
  }
  const record = target({
    binDir: bin, programs: { topics: path.join(bin, 'kafka-topics') }, allow: ['regex(console-consumer --topic orders)'], writes: true,
  });
  const decision = steady(() => kafkaKind.decide(record, 'console-consumer --topic orders', env));
  assert.equal(decision.allowed, true);
  const copy = { ...record, programs: { ...record.programs } };
  const result = await kafkaKind.perform(copy, decision, ctx);
  assert.equal(JSON.parse(result.stdout).program, 'kafka-console-consumer', 'a copy of the target is looked up again');
});

test('kafka: the notes for the agent say what ksproxy sets, which clients need writes, and that a named client may consume', () => {
  const notes = kafkaKind.agentSection(target({ allow: ['topics --list'] }));
  assert.ok(notes.includes('ksproxy gives `--bootstrap-server` and, when the user set a client configuration, `--command-config` to every client, so those two are always refused.'));
  assert.ok(notes.includes('Other options whose value is a server, a file, a configuration or a property (`--zookeeper`, `--broker-list`, `--config`, `--consumer.config`, `--command-property`, `--producer-props` and the like, and any option whose name holds file, config, propert or props) are refused, unless a rule writes that option and its value. An option that sets properties, such as `--command-property` or `--producer-props`, takes every word after it up to the next word that starts with `-` as its values, and the rule must write each one. A start of such a name, even one letter, counts as that option, such as `--zoo` or `-z` for `--zookeeper`, and so does `--offset` (write it with its value, such as `--offset earliest`); not a start are the everyday options `--topic`, `--group`, `--partition`, `--partitions`, `--max-messages`, `--from-beginning`, `--timeout-ms`, `--replication-factor`, `--entity-name`, `--entity-type` and `--formatter` (but `--topic` of reassign-partitions, which has no such option and takes it as `--topics-to-move-json-file`), and, for the client that has it, `--broker` of configs, `--offsets` of groups and `--consumer`, `--producer` and `--authorizer` of acls; for the six clients of the table a start of a write flag, such as `--del`, is that write flag. A word that points at a file on this machine is refused, unless a rule writes that exact word.'));
  assert.ok(notes.includes('Write flags (--create,'));
  assert.ok(notes.includes('for the six clients above'));
  assert.ok(notes.includes('Messages are produced or consumed only by a client outside the table that a rule names, such as `console-producer` or `console-consumer`, and such a client runs only when writes are on: ksproxy does not know what it does, and even a consumer stores the position of its group on the cluster and may create a topic. Writes are off here.'));
  assert.ok(!notes.includes('broker-api-versions and') && !notes.includes('log-dirs,'), 'the clients of the table are not listed as clients outside it');
  assert.ok(!notes.includes('not available'));
});

// ------------------------------------------------------------------------------------------- round 2: ways of matching

test('matchNamedFlags takes a way: the ways of matchNamed that name every flag, counted from 0', () => {
  const rule = 'regex(r -x \\S+|r \\S+ \\S+)';
  assert.deepEqual(matchNamedFlags(['r', '-x', 'a'], rule, 0), [true, true, false]);
  assert.equal(matchNamedFlags(['r', '-x', 'a'], rule, 1), null, 'the other way does not name -x');
  assert.equal(matchNamedFlags(['r', 'a'], 'r *', 1), null, 'a word rule has one way');
  assert.deepEqual(matchNamedFlags(['r', 'a'], 'r *', 0), [true, false]);
});

test('two alternatives that each write one of two flags pass the flag test of main; a fixed option needs a way that names it', () => {
  assert.equal(command(['regex(r -x \\S+|r \\S+ -y)'], 'r -x -y').allowed, true, 'as on main');
  assert.equal(command(['regex(r -x -y)'], 'r -x -y').allowed, true);
  assert.equal(kafka({ allow: ['regex(topics --describe --topic \\S+|topics --list \\S+)'] }, 'topics --describe --list').unmatched, true, 'no alternative matches');
  assert.equal(kafka({ allow: ['regex(topics --describe --list)'] }, 'topics --describe --list').allowed, true);
  assert.deepEqual(command(['regex(report --format json|report \\S+ \\S+)'], 'report --format --format'), repeated('--format'));
});

test('a flag in a group that the match may skip is named when the group was used', () => {
  assert.equal(command(['regex(report( --format)? json)'], 'report --format json').allowed, true);
  assert.equal(command(['regex(r( -v)? \\w+)'], 'r -v abc').allowed, true);
  assert.equal(command(['regex(ls( -l| -a)+)'], 'ls -l -a').allowed, true, 'a repeated group that must run once');
  assert.equal(kafka({ allow: ['regex(topics( --list)?( \\S+)*)'] }, 'topics --list').allowed, true);
});

// ------------------------------------------------------------------------------------------------ round 2, the rest

test('kafka: a closed option is the reason, before the first word, whatever the rules name', () => {
  const extra = { writes: true, programs: withClients(['console-producer']), allow: ['console-producer ...', 'regex(console-producer --topic \\S+)'] };
  assert.deepEqual(kafka(extra, 'console-producer --topic a --bootstrap-server b'), setByKsproxy('--bootstrap-server'));
  assert.deepEqual(kafka({ allow: [] }, 'nothing --b x'), setByKsproxy('--bootstrap-server'));
});

test('kafka: "--" and "-" are not options that ksproxy sets', () => {
  assert.equal(kafka({ allow: ['topics --list --'] }, 'topics --list --').allowed, true);
  assert.equal(kafka({ allow: ['topics --list -'] }, 'topics --list -').allowed, true);
});

// ----------------------------------------------------------------------------------------- round 3: the flag test

test('never narrower than main: a flag that the pattern writes whole passes, whichever way matched it', () => {
  for (const [rule, input] of [
    ['regex(usage (-a|-b) \\S+)', 'usage -a -b'], ['regex(usage (-a|-b) \\S+)', 'usage -b -a'], ['regex(usage (-a|-b) \\S+)', 'usage -a -a'],
    ['regex(usage -a \\S+|usage \\S+ -b)', 'usage -a -b'], ['regex(usage -a \\S+|usage \\S+ -b)', 'usage -a -a'], ['regex(r -x \\S+|r \\S+ -y)', 'r -x -y'],
  ]) {
    assert.equal(command([rule], input).allowed, true, `${input} with ${rule}`);
  }
  assert.equal(kafka({ allow: ['regex(topics (--describe --topic|--list) \\S+)'] }, 'topics --list --describe').allowed, true);
});

test('the file decides: a flag in a group that may be skipped is allowed when the group was used', () => {
  assert.equal(command(['regex(stats( --json)?)'], 'stats --json').allowed, true);
  assert.equal(command(['regex(stats( --json)?)'], 'stats').allowed, true);
  for (const [rule, input] of [
    ['regex(r( -b| -a)*)', 'r -a -b'], ['regex(r( -a)?( -b)?)', 'r -b'], ['regex(r -a( -b)*)', 'r -a -b -b'], ['regex(r( -a){0,2})', 'r -a -a'], ['regex(r(?: -b)?)', 'r -b'],
  ]) {
    assert.equal(command([rule], input).allowed, true, `${input} with ${rule}`);
  }
  assert.equal(kafka({ allow: ['regex(topics( --list)?( \\S+)*)'] }, 'topics --list').allowed, true);
  for (const [rule, input] of [['regex(r \\S+)', 'r -x'], ['regex(r .*)', 'r a -x'], ['regex(r(?: -x){0}( \\S+)*)', 'r -x']]) {
    assert.equal(command([rule], input).unmatched, true, `a flag that the pattern writes nowhere, or never uses: ${input} with ${rule}`);
  }
});

test('a check that main refused whatever the rules opens only for a word that the way names, never by the text test alone', () => {
  assert.equal(command(['regex(report( --format)? json)'], 'report --format json').allowed, true, 'the way names --format');
  assert.deepEqual(command(['regex(report --format json|report \\S+ \\S+)'], 'report --format --format'), repeated('--format'), 'the second --format is written but not named');
  assert.deepEqual(command(['regex(usage (--format|-x) \\S+)'], 'usage -x --format'), repeated('--format'));
  assert.deepEqual(kafka({ writes: false, allow: ['regex(topics --list|topics \\S+ --delete)'] }, 'topics --delete --delete'), writesOff('--delete'), 'the write flag that \\S+ took is not named: no needs');
  assert.deepEqual(kafka({ writes: true, allow: ['regex(topics --list --delete|topics --list \\S+)'] }, 'topics --list --delete').allowed, true);
  assert.deepEqual(kafka({ writes: true, allow: ['regex(topics --describe \\S+|topics --describe --delete x)'] }, 'topics --describe --delete'), notNamedHere('--delete'), 'written, but no way that matched names it');
});

test('matchNamedFlags goes past way 0 of matchNamed: a flag in a skippable group that only a later way names', () => {
  const rule = 'regex(r( x)? \\S+|r \\S+( -a)?)';
  assert.deepEqual(matchNamed(['r', 'x', '-a'], rule, 0), [true, true, false], 'way 0 names x, and \\S+ takes -a');
  assert.deepEqual(matchNamedFlags(['r', 'x', '-a'], rule, 0), [true, false, true], 'the first way that counts is way 1');
  assert.equal(matchNamedFlags(['r', 'x', '-a'], rule, 1), null);
  assert.equal(command([rule], 'r x -a').allowed, true, 'main: unmatched, since -a is in a group that may be skipped');
});

test('the pair rule: two alternatives that each name one of two words do not open a check that tests every word', () => {
  // The checks that main made whatever the rules go through every word of the command: one way must name each word
  // they would refuse. The flag test of main is not such a check: it stays the text test, as on main.
  assert.deepEqual(command(['regex(report --format \\S+|report \\S+ -q)'], 'report --format -q', ['--format', 'text', '-q']), repeated('-q'));
  assert.equal(command(['regex(report --format -q)'], 'report --format -q', ['--format', 'text', '-q']).allowed, true);
  assert.deepEqual(kafka({ allow: ['regex(topics --zookeeper \\S+|topics \\S+ --consumer.config)'] }, 'topics --zookeeper --consumer.config'), fixedOption('--zookeeper', valueNeeds('--zookeeper')), 'way 0 names --zookeeper but not its value');
});

// ----------------------------------------------------------------------------------- round 4: write flags must be named


test('kafka: with writes on, a write flag passes only when the way that allows the command names it where it stands', () => {
  const allow = ['regex(topics --delete --topic logs-old|topics --describe .*)'];
  assert.deepEqual(kafka({ writes: true, allow }, 'topics --describe --topic orders --delete'), notNamedHere('--delete'));
  assert.deepEqual(kafka({ writes: true, allow }, 'topics --describe --topic orders --del'), writeRule('--del'), 'an abbreviation that the pattern does not write: no rule matched, as on main');
  assert.equal(kafka({ writes: true, allow }, 'topics --delete --topic logs-old').allowed, true);
  assert.equal(kafka({ writes: true, allow }, 'topics --describe --topic orders').allowed, true);
  const reset = ['regex(groups --reset-offsets --group g1 --topic t --to-earliest --execute|groups --reset-offsets .*)'];
  assert.deepEqual(kafka({ writes: true, allow: reset }, 'groups --reset-offsets --group g2 --topic t --to-earliest --execute'), notNamedHere('--to-earliest'),
    'a dry-run rule does not become a real run because another alternative writes --execute');
  assert.equal(kafka({ writes: true, allow: reset }, 'groups --reset-offsets --group g1 --topic t --to-earliest --execute').allowed, true);
  assert.equal(kafka({ writes: true, allow: ['regex(topics (--describe|--delete) \\S+)'] }, 'topics --describe --delete').allowed, false, '\\S+ took --delete');
  assert.equal(kafka({ writes: true, allow: ['regex(topics( --delete)? --topic \\S+)'] }, 'topics --delete --topic orders').allowed, true, 'the group that was used names it');
  assert.equal(kafka({ writes: true, allow: ['topics --delete --topic *'] }, 'topics --delete --topic orders').allowed, true);
  assert.deepEqual(kafka({ writes: true, allow: ['topics ...'] }, 'topics --delete'), writeRule('--delete'), 'no rule matched: as on main');
  assert.equal(kafka({ writes: true, allow: ['regex(topics --describe .*)', 'regex(topics --describe --topic \\S+ --delete)'] }, 'topics --describe --topic orders --delete').allowed, true, 'a later rule that names it allows');
});

// ------------------------------------------------------------------------ round 5: a word that touches an open part

test('kafka: a word that touches an open part of the pattern is not named, so it is decided as on main', () => {
  for (const [rule, input] of [
    ['regex(.*--delete --topic a)', 'topics --delete --topic a'], ['regex(topics \\S*--delete --topic \\S+)', 'topics --delete --topic a'],
    ['regex(topics \\S*--delete --topic \\S+)', 'topics --delete --topic a/b'], ['regex(topics --delete.* --topic \\S+)', 'topics --delete --topic a'],
    ['regex(topics --delete.* --topic \\S+)', 'topics --delete --topic a/b'], ['regex(topics --delete[a-z]* --topic \\S+)', 'topics --delete --topic a'],
    ['regex(topics --delete[a-z]* --topic \\S+)', 'topics --delete --topic a/b'],
  ]) {
    assert.deepEqual(kafka({ writes: true, allow: [rule] }, input), writeRule('--delete'), `${input} with ${rule}`);
  }
  for (const rule of ['regex(\\S*console-producer --topic \\S+)', 'regex(console-producer\\S* --topic \\S+)']) {
    assert.deepEqual(kafka({ writes: true, allow: [rule], programs: withClients(['console-producer']) }, 'console-producer --topic a'), unknown('console-producer'), rule);
  }
  for (const rule of ['regex(topics --describe --zookeeper.*)', 'regex(topics --describe --zookeeper\\S* \\S+)']) {
    assert.deepEqual(kafka({ allow: [rule] }, 'topics --describe --zookeeper x'), fixedOption('--zookeeper'), rule);
  }
  assert.deepEqual(kafka({ allow: ['regex(topics --describe \\S*/etc/passwd)'] }, 'topics --describe /etc/passwd'), pathRefused('/etc/passwd'));
});

test('command: a word that touches an open part of the pattern is not named, so it is decided as on main', () => {
  for (const rule of ['regex(report --format.*)', 'regex(report --format\\S* \\S+)', 'regex(report( --format)?\\S* json)']) {
    assert.deepEqual(command([rule], 'report --format json'), repeated('--format'), rule);
  }
  for (const rule of ['regex(\\S*--version)', 'regex(--version.*)']) assert.deepEqual(command([rule], '--version'), dashRefused, rule);
  for (const rule of ['regex(run \\S*a"b)', 'regex(run a"b\\S*)']) assert.deepEqual(command([rule], 'run a"b'), charRefused('"'), rule);
  for (const rule of ['regex(r -x.*)', 'regex(r .*-x)']) assert.equal(command([rule], 'r -x').unmatched, true, rule);
});

test('a word in a group, or before one, still stands alone and is named', () => {
  assert.equal(kafka({ allow: ['regex(topics --list( \\S+)?)'] }, 'topics --list').allowed, true);
  assert.deepEqual(kafka({ allow: ['regex(topics --describe --zookeeper( \\S+)?)'] }, 'topics --describe --zookeeper x'), fixedOption('--zookeeper', valueNeeds('--zookeeper')), 'round 6: the value is not named');
  assert.equal(command(['regex(report --format( \\S+)?)'], 'report --format json').allowed, true);
});

test('a rule that the base names nothing for still has the flag test of main', () => {
  assert.equal(command(['regex(r\\b -x)'], 'r -x').allowed, true, 'written whole, as on main');
  assert.equal(command(['regex(\\br -x \\S+)'], 'r -x -x').allowed, true);
  assert.equal(command(['regex((r) -x \\1)'], 'r -x r').allowed, true, 'a backreference');
  assert.deepEqual(command(['regex(\\breport --format json)'], 'report --format json'), repeated('--format'), 'names nothing, so the fixed option stays closed, as on main');
  assert.equal(kafka({ allow: ['regex(\\btopics --list)'] }, 'topics --list').allowed, true);
  assert.deepEqual(matchNamedFlags(['r', '-x'], 'regex(r\\b -x)'), [false, false]);
});

// ------------------------------------------------------------------- round 6: a fixed option opens only with its value

test('kafka: an option of the fixed list that a rule names opens only when the same way names its value', () => {
  const rows = [
    [['topics --describe --zookeeper *'], 'topics --describe --zookeeper 127.0.0.1:2', '--zookeeper'],
    [['configs --describe --entity-type users --zookeeper *'], 'configs --describe --entity-type users --zookeeper 127.0.0.1:2', '--zookeeper'],
    [['regex(configs --describe --entity-type brokers --bootstrap-controller( \\S+)?)'], 'configs --describe --entity-type brokers --bootstrap-controller 127.0.0.1:2', '--bootstrap-controller'],
    [['regex(topics --describe --command-property \\S+)'], 'topics --describe --command-property bootstrap.servers=127.0.0.1:2', '--command-property'],
    [['regex(topics --describe --command-property \\S+)'], 'topics --describe --command-property sasl.kerberos.kinit.cmd=id', '--command-property'],
    [['regex(topics --describe --command-property \\S+)'], 'topics --describe --command-property ssl.truststore.location=/etc/passwd', '--command-property'],
    [['log-dirs --describe --admin.config *'], 'log-dirs --describe --admin.config c.properties', '--admin.config'],
    [['configs --describe --entity-type topics --zk-tls-config-file *'], 'configs --describe --entity-type topics --zk-tls-config-file etc/passwd', '--zk-tls-config-file'],
    [['configs --describe --entity-type topics --zk-tls-config-file *'], 'configs --describe --entity-type topics --zk-tls-config-file file:/etc/passwd', '--zk-tls-config-file'],
    [['groups --reset-offsets --group * --from-file *'], 'groups --reset-offsets --group g --from-file offsets.csv', '--from-file'],
    [['topics --describe --broker-list *'], 'topics --describe --broker-list 127.0.0.1:2', '--broker-list'],
  ];
  for (const writes of [false, true]) {
    for (const [allow, input, option] of rows) {
      const decision = kafka({ writes, allow, programs: withClients(['console-consumer']) }, input);
      assert.deepEqual(decision, fixedOption(option, needsFor(option)), `${input} with ${allow[0]}`);
    }
  }
  const consumer = { writes: true, programs: withClients(['console-consumer']) };
  assert.deepEqual(kafka({ ...consumer, allow: ['regex(console-consumer --topic \\S+ --consumer-property \\S+)'] }, 'console-consumer --topic a --consumer-property bootstrap.servers=127.0.0.1:2'), fixedOption('--consumer-property', everyNeeds('--consumer-property')));
  assert.deepEqual(kafka({ ...consumer, allow: ['regex(console-consumer --topic \\S+ --consumer.config \\S+)'] }, 'console-consumer --topic a --consumer.config c.properties'), fixedOption('--consumer.config', valueNeeds('--consumer.config')));
  assert.equal(kafka({ ...consumer, allow: ['console-consumer --topic * --consumer-property group.id=g1'] }, 'console-consumer --topic a --consumer-property group.id=g1').allowed, true);
});

test('kafka: the forms that write the value are allowed, two words or glued, and the option as the last word', () => {
  assert.equal(kafka({ allow: ['topics --describe --zookeeper zk1.example.com:2181'] }, 'topics --describe --zookeeper zk1.example.com:2181').allowed, true);
  assert.deepEqual(kafka({ allow: ['topics --describe --zookeeper zk1.example.com:2181'] }, 'topics --describe --zookeeper zk2:2181'), fixedOption('--zookeeper'), 'no rule matched: nothing named');
  const two = ['regex(topics --describe --command-property (retries=1|retries=2))'];
  assert.equal(kafka({ allow: two }, 'topics --describe --command-property retries=1').allowed, true);
  assert.equal(kafka({ allow: two }, 'topics --describe --command-property retries=2').allowed, true);
  assert.deepEqual(kafka({ allow: two }, 'topics --describe --command-property retries=3'), fixedOption('--command-property'), 'no rule matched: nothing named');
  assert.equal(kafka({ allow: ['topics --describe --zookeeper=zk1:2181'] }, 'topics --describe --zookeeper=zk1:2181').allowed, true, 'glued: the whole word is named');
  assert.deepEqual(kafka({ allow: ['regex(topics --describe --zookeeper=\\S+)'] }, 'topics --describe --zookeeper=zk1:2181'), fixedOption('--zookeeper=zk1:2181'), 'glued to an open part: not named');
  assert.deepEqual(kafka({ allow: ['topics --describe *'] }, 'topics --describe --zookeeper=zk1:2181'), fixedOption('--zookeeper=zk1:2181'));
  assert.equal(kafka({ allow: ['topics --describe --zookeeper'] }, 'topics --describe --zookeeper').allowed, true, 'the last word: the option alone');
  assert.equal(kafka({ allow: ['regex(topics --describe --zookeeper( \\S+)?)'] }, 'topics --describe --zookeeper').allowed, true);
  assert.equal(kafka({ allow: ['topics --describe --zookeeper zk1:2181 --topic *'] }, 'topics --describe --zookeeper zk1:2181 --topic orders').allowed, true);
  assert.deepEqual(kafka({ allow: ['topics --describe --zookeeper * --topic *'] }, 'topics --describe --zookeeper zk1:2181 --topic orders'), fixedOption('--zookeeper', valueNeeds('--zookeeper')));
});

test('kafka: a way that names the option and another way that names its value do not add up; the refusal is fixed', () => {
  const allow = ['regex(topics --describe --zookeeper \\S+|topics --describe \\S+ zk1:2181)'];
  const decision = kafka({ allow }, 'topics --describe --zookeeper zk1:2181');
  assert.deepEqual(decision, fixedOption('--zookeeper', valueNeeds('--zookeeper')));
  assert.equal(decision.unmatched, undefined, 'never sent to the reviewer');
  assert.equal(kafka({ allow: ['regex(topics --describe --zookeeper zk1:2181|topics --describe \\S+ \\S+)'] }, 'topics --describe --zookeeper zk1:2181').allowed, true);
  assert.deepEqual(kafka({ allow: ['regex(topics --describe --bootstrap-server \\S+)'] }, 'topics --describe --bootstrap-server h:1'), setByKsproxy('--bootstrap-server', { needs: 'the option --bootstrap-server is set by ksproxy for this target and cannot be given' }), 'still closed for every rule');
  assert.equal(kafka({ allow: ['regex(topics --list( \\S+)?)'] }, 'topics --list').allowed, true, 'not a fixed option: as in round 5');
  assert.equal(command(['regex(report --format( \\S+)?)'], 'report --format json').allowed, true, 'the command kind: named is enough');
});

// ----------------------------------------------------------- round 7: an abbreviation of an option of the fixed list

test('kafka: an abbreviation of an option of the fixed list is that option: it opens only with its value', () => {
  assert.deepEqual(kafka({ allow: ['topics --describe --zoo *'] }, 'topics --describe --zoo 127.0.0.1:2'), fixedOption('--zoo', valueNeeds('--zoo')));
  assert.deepEqual(kafka({ allow: ['regex(topics --describe --zoo \\S+)'] }, 'topics --describe --zoo 127.0.0.1:2'), fixedOption('--zoo', valueNeeds('--zoo')));
  assert.equal(kafka({ allow: ['topics --describe --zoo zk1.example.com:2181'] }, 'topics --describe --zoo zk1.example.com:2181').allowed, true);
  assert.deepEqual(kafka({ allow: ['topics --describe --zoo=*'] }, 'topics --describe --zoo=127.0.0.1:2'), fixedOption('--zoo=127.0.0.1:2'));
  assert.deepEqual(kafka({ allow: ['configs --describe --entity-type brokers --bootstrap-c *'] }, 'configs --describe --entity-type brokers --bootstrap-c 127.0.0.1:2'), fixedOption('--bootstrap-c', valueNeeds('--bootstrap-c')));
  assert.deepEqual(kafka({ allow: ['topics --describe --command-p *'] }, 'topics --describe --command-p bootstrap.servers=127.0.0.1:2'), fixedOption('--command-p', everyNeeds('--command-p')));
  assert.deepEqual(kafka({ allow: ['log-dirs --describe --broker-l *'] }, 'log-dirs --describe --broker-l 127.0.0.1:2'), fixedOption('--broker-l', valueNeeds('--broker-l')));
  assert.deepEqual(kafka({ allow: ['topics --describe --ZK *'] }, 'topics --describe --ZK 127.0.0.1:2'), fixedOption('--ZK', valueNeeds('--ZK')), 'in capitals too');
  assert.deepEqual(kafka({ allow: ['groups --describe --group * --consumer.c *'] }, 'groups --describe --group g --consumer.c c.properties'), fixedOption('--consumer.c', valueNeeds('--consumer.c')));
  assert.equal(kafka({ allow: ['log-dirs --describe --broker-l 1,2'] }, 'log-dirs --describe --broker-l 1,2').allowed, true);
  assert.equal(kafka({ allow: ['topics --describe --z'] }, 'topics --describe --z').allowed, true, 'one letter is a start too; as the last word it needs only itself');
});

test('kafka: a whole option of the six clients that is a start of a fixed name keeps its answer', () => {
  assert.equal(kafka({ allow: ['configs --describe --broker *'] }, 'configs --describe --broker 1').allowed, true, '--broker of kafka-configs');
  assert.equal(kafka({ allow: ['groups --describe --group * --offsets'] }, 'groups --describe --group g --offsets').allowed, true, '--offsets of kafka-consumer-groups');
  const acls = { writes: true, allow: ['acls --add --allow-principal * --consumer --topic * --group *', 'acls --add --allow-principal * --producer --topic *'] };
  assert.equal(kafka(acls, 'acls --add --allow-principal User:a --consumer --topic orders --group g').allowed, true, '--consumer of kafka-acls');
  assert.equal(kafka(acls, 'acls --add --allow-principal User:a --producer --topic orders').allowed, true, '--producer of kafka-acls');
  assert.equal(kafka({ writes: true, allow: ['acls --add --allow-principal * --operation * --topic *'] }, 'acls --add --allow-principal User:a --operation Read --topic orders').allowed, true);
  assert.equal(kafka({ writes: true, allow: ['configs --alter --entity-type topics --entity-name * --add-config *'] }, 'configs --alter --entity-type topics --entity-name orders --add-config retention.ms=1').allowed, true, 'a write flag');
  assert.equal(kafka({ writes: true, allow: ['topics --delete --topic *'] }, 'topics --delete --topic orders').allowed, true);
  assert.deepEqual(kafka({ allow: ['topics --describe --config *'] }, 'topics --describe --config x'), fixedOption('--config', valueNeeds('--config')), '--config is a generic fixed option, as in round 6');
  assert.equal(kafka({ allow: ['configs --describe --all --entity-type topics'] }, 'configs --describe --all --entity-type topics').allowed, true);
  assert.equal(kafka({ writes: true, allow: ['topics --del --topic *'] }, 'topics --del --topic orders').allowed, true, 'a start of a write flag is a write flag');
  assert.deepEqual(kafka({ allow: ['console-consumer --topic * --zoo *'], programs: withClients(['console-consumer']), writes: true }, 'console-consumer --topic a --zoo 127.0.0.1:2'), fixedOption('--zoo', valueNeeds('--zoo')), 'round 8: a client outside the table too');
});

// ------------------------------------------------------------- base fix 5: a space that may be missing names nothing

test('a flag before a space that may be missing is written whole, as on main, but not named', () => {
  assert.equal(command(['regex(r --force(?: ?).*)'], 'r --force').unmatched, true, 'a group right after the flag: not written whole, as on main');
  for (const rule of ['regex(r --force ?.*)', 'regex(r --force *.*)', 'regex(r --force {0,1}.*)', 'regex(r --force ??.*)']) {
    assert.equal(command([rule], 'r --force').allowed, true, rule);
    assert.deepEqual(command([rule], 'r --force', ['--force']), repeated('--force'), `not named, so a fixed option stays closed: ${rule}`);
  }
  assert.equal(command(['regex(r --force +.*)'], 'r --force x', ['--force']).allowed, true, 'a space that must be there names it');
  assert.equal(kafka({ allow: ['regex(topics --list ?.*)'] }, 'topics --list').allowed, true);
  assert.deepEqual(kafka({ writes: true, allow: ['regex(topics --delete ?.*)'] }, 'topics --delete'), notNamedHere('--delete'), 'a write flag must be named');
  assert.deepEqual(kafka({ allow: ['regex(topics --describe --zookeeper ?.*)'] }, 'topics --describe --zookeeper zk1:2181'), fixedOption('--zookeeper'), 'not named: no needs');
});

// ------------------------------------------- round 8: a start of a fixed name for a client outside the table

test('kafka: for a client outside the table every start of a fixed name is that option: it opens only with its value', () => {
  const outside = (allow, input) => kafka({ writes: true, allow, programs: withClients(['console-consumer']) }, input);
  assert.deepEqual(outside(['console-consumer --topic * --zoo *'], 'console-consumer --topic orders --zoo 127.0.0.1:2'), fixedOption('--zoo', valueNeeds('--zoo')));
  assert.deepEqual(outside(['console-consumer --topic * --consumer.c *'], 'console-consumer --topic orders --consumer.c c.properties'), fixedOption('--consumer.c', valueNeeds('--consumer.c')));
  assert.deepEqual(outside(['console-consumer --topic * --offset *'], 'console-consumer --topic orders --offset earliest'), fixedOption('--offset', valueNeeds('--offset')));
  assert.equal(outside(['console-consumer --topic * --offset earliest'], 'console-consumer --topic orders --offset earliest').allowed, true);
  assert.deepEqual(outside(['console-consumer --topic * --consumer *'], 'console-consumer --topic orders --consumer x'), fixedOption('--consumer', everyNeeds('--consumer')), 'no whole options outside the table');
  assert.deepEqual(outside(['console-consumer --topic * --offsets *'], 'console-consumer --topic orders --offsets x'), fixedOption('--offsets', valueNeeds('--offsets')));
  assert.equal(outside(['console-consumer --topic * --consumer'], 'console-consumer --topic orders --consumer').allowed, true, 'the last word: the option alone');
  const decision = outside(['regex(console-consumer --topic \\S+ --offset \\S+)'], 'console-consumer --topic orders --offset earliest');
  assert.deepEqual(decision, fixedOption('--offset', valueNeeds('--offset')));
  assert.equal(decision.unmatched, undefined, 'a fixed refusal, never reviewed');
  assert.equal(outside(['console-consumer --topic * --max-messages *'], 'console-consumer --topic orders --max-messages 5').allowed, true);
  assert.equal(kafka({ allow: ['groups --describe --group * --offsets'] }, 'groups --describe --group g --offsets').allowed, true, 'the six: a whole option, as now');
  assert.equal(kafka({ writes: true, allow: ['acls --add --allow-principal * --consumer --topic * --group *'] }, 'acls --add --allow-principal User:a --consumer --topic orders --group g').allowed, true);
});

// ------------------------------------------- round 9: every start of a fixed name, one letter too, and several values

const anyClient = (allow, input, writes = true) => kafka({ writes, allow, programs: withClients(['console-consumer', 'delete-records', 'reassign-partitions', 'producer-perf-test', 'verifiable-consumer']) }, input);

test('kafka: a start of a name whose value is a file, a configuration or a property is that option', () => {
  const rows = [
    ['acls --list --authorizer-prop *', 'acls --list --authorizer-prop zookeeper.connect=x:2181', '--authorizer-prop'],
    ['acls --list --authorizer-p *', 'acls --list --authorizer-p zookeeper.connect=x:2181', '--authorizer-p'],
    ['console-consumer --topic * --formatter-c *', 'console-consumer --topic orders --formatter-c f.properties', '--formatter-c'],
    ['delete-records --offset-json *', 'delete-records --offset-json x.json', '--offset-json'],
    ['reassign-partitions --topics-to-move-json *', 'reassign-partitions --topics-to-move-json x.json', '--topics-to-move-json'],
    ['topics --create --topic * --conf *', 'topics --create --topic orders --conf retention.ms=1', '--conf'],
    ['console-consumer --topic * --prop *', 'console-consumer --topic orders --prop print.key=true', '--prop'],
  ];
  for (const [rule, input, option] of rows) {
    assert.deepEqual(anyClient([rule], input), fixedOption(option, needsFor(option)), `${input} with ${rule}`);
    assert.deepEqual(anyClient([`regex(${rule.replaceAll(' *', ' \\S+')})`], input), fixedOption(option, needsFor(option)), `${input} with the regex form`);
  }
  assert.equal(anyClient(['acls --list --authorizer-prop zookeeper.connect=zk1:2181'], 'acls --list --authorizer-prop zookeeper.connect=zk1:2181').allowed, true, 'the value written out');
  assert.equal(anyClient(['acls --list --authorizer *'], 'acls --list --authorizer kafka.security.authorizer.AclAuthorizer').allowed, true, '--authorizer of kafka-acls is a whole option');
});

test('kafka: the everyday options keep an open value for every client, also outside the table', () => {
  const everyday = ['--topic *', '--group *', '--partition *', '--partitions *', '--max-messages *', '--from-beginning', '--timeout-ms *', '--replication-factor *', '--entity-name *', '--entity-type *', '--offset earliest'];
  for (const client of ['topics', 'groups', 'configs', 'console-consumer', 'verifiable-consumer', 'delete-records']) {
    for (const option of everyday) {
      const input = `${client} ${option.replace('*', 'orders')}`;
      assert.equal(anyClient([`${client} ${option}`], input).allowed, true, input);
    }
  }
  assert.deepEqual(anyClient(['console-consumer --topics *'], 'console-consumer --topics orders'), fixedOption('--topics', valueNeeds('--topics')), 'a longer start is not the everyday name');
});

test('kafka: a start of one letter counts, with one dash or two', () => {
  for (const word of ['--z', '-z', '--Z', '-k', '--t', '--p', '--a', '--o', '--f']) {
    assert.deepEqual(kafka({ allow: [`topics --describe ${word} *`] }, `topics --describe ${word} x:2181`), fixedOption(word, needsFor(word)), word);
    assert.equal(kafka({ allow: [`topics --describe ${word} zk1:2181`] }, `topics --describe ${word} zk1:2181`).allowed, true, `${word} with its value written`);
    assert.deepEqual(kafka({ allow: ['topics ...'] }, `topics ${word}=x:2181`), fixedOption(`${word}=x:2181`), `${word} under a wildcard`);
  }
  assert.equal(kafka({ allow: ['topics --describe --z'] }, 'topics --describe --z').allowed, true, 'the last word: the option alone');
  assert.equal(kafka({ allow: ['topics --list -- *'] }, 'topics --list -- x').allowed, true, '"--" alone is no option');
  assert.equal(kafka({ allow: ['topics --list - *'] }, 'topics --list - x').allowed, true, '"-" alone is no option');
  for (const word of ['--x', '-q', '--e', '--l']) assert.equal(kafka({ allow: [`topics --describe ${word} *`] }, `topics --describe ${word} y`).allowed, true, `${word} starts no fixed name`);
  assert.equal(kafka({ allow: ['topics --describe --topic *'] }, 'topics --describe --topic orders').allowed, true);
});

test('kafka: an option that sets properties takes several values, and the rule must write each of them', () => {
  const perf = (rule, input) => anyClient([rule], input);
  assert.deepEqual(perf('producer-perf-test --topic * --producer-props *', 'producer-perf-test --topic orders --producer-props bootstrap.servers=x:9092'), fixedOption('--producer-props', everyNeeds('--producer-props')));
  assert.deepEqual(perf('producer-perf-test --topic * --producer-props acks=1 *', 'producer-perf-test --topic orders --producer-props acks=1 bootstrap.servers=x:9092'), fixedOption('--producer-props', everyNeeds('--producer-props')));
  assert.deepEqual(perf('regex(producer-perf-test --topic \\S+ --producer-props acks=1 \\S+)', 'producer-perf-test --topic orders --producer-props acks=1 bootstrap.servers=x:9092'), fixedOption('--producer-props', everyNeeds('--producer-props')));
  assert.equal(perf('producer-perf-test --topic * --producer-props acks=1 linger.ms=5', 'producer-perf-test --topic orders --producer-props acks=1 linger.ms=5').allowed, true);
  assert.equal(perf('producer-perf-test --topic * --producer-props acks=1 --num-records *', 'producer-perf-test --topic orders --producer-props acks=1 --num-records 5').allowed, true, 'the values end at the next option');
  assert.deepEqual(kafka({ allow: ['topics --describe --command-property acks=1 *'] }, 'topics --describe --command-property acks=1 bootstrap.servers=x:9092'), fixedOption('--command-property', everyNeeds('--command-property')));
  assert.deepEqual(kafka({ allow: ['topics --describe --command-p acks=1 *'] }, 'topics --describe --command-p acks=1 b'), fixedOption('--command-p', everyNeeds('--command-p')), 'a start of it too');
  assert.deepEqual(kafka({ allow: ['topics --describe --command-property=acks=1 *'] }, 'topics --describe --command-property=acks=1 b'), fixedOption('--command-property=acks=1', everyNeeds('--command-property')), 'glued: the words after it count too');
  assert.equal(kafka({ allow: ['topics --describe --command-property acks=1 --topic *'] }, 'topics --describe --command-property acks=1 --topic orders').allowed, true);
  assert.deepEqual(perf('console-consumer --topic * --consumer-props *', 'console-consumer --topic orders --consumer-props a=1'), fixedOption('--consumer-props', everyNeeds('--consumer-props')), 'a name that holds props');
  assert.deepEqual(perf('console-consumer --topic * --consumer-props a=1 *', 'console-consumer --topic orders --consumer-props a=1 b=2'), fixedOption('--consumer-props', everyNeeds('--consumer-props')), 'and takes several values');
  assert.deepEqual(perf('console-consumer --topic * --my-property a=1 *', 'console-consumer --topic orders --my-property a=1 b=2'), fixedOption('--my-property', everyNeeds('--my-property')), 'so does a name that holds propert');
  assert.equal(kafka({ allow: ['topics --describe --zookeeper zk1:2181 *'] }, 'topics --describe --zookeeper zk1:2181 orders').allowed, true, 'one value for an option that does not set properties');
});

test('kafka: a rule that names a fixed option but leaves its value open gets the warning, and the refusal carries needs', () => {
  const warned = (allow, writes = false) => kafkaKind.ruleWarnings(one({ allow, writes }));
  const say = (n, word) => `allow[${n}]: this rule never allows anything: write the value of "${word}" in the rule`;
  const sayEvery = (n, word) => `allow[${n}]: this rule never allows anything: write every value of "${word}" in the rule`;
  assert.deepEqual(warned(['log-dirs --describe --broker-list *']), [say(0, '--broker-list')]);
  assert.deepEqual(warned(['topics --list', 'topics --describe --zookeeper *']), [say(1, '--zookeeper')]);
  assert.deepEqual(warned(['topics --create --topic * --config *'], true), [say(0, '--config')]);
  assert.deepEqual(warned(['topics --create --topic * --config *']), [say(0, '--config')]);
  assert.deepEqual(warned(['topics --describe --zoo * --topic *']), [say(0, '--zoo')]);
  assert.deepEqual(warned(['topics --describe --command-property acks=1 *']), [sayEvery(0, '--command-property')]);
  assert.deepEqual(warned(['regex(topics --describe --zookeeper \\S+)']), [say(0, '--zookeeper')]);
  assert.deepEqual(warned(['regex(log-dirs --describe --broker-list \\S+ --topic-list \\S+)']), [say(0, '--broker-list')]);
  assert.deepEqual(warned(['regex(log-dirs --describe --admin\\.config \\S+)']), [say(0, '--admin.config')]);
  for (const rule of ['topics --describe --zookeeper zk1:2181', 'topics --describe --zookeeper', 'topics --describe --zookeeper ...', 'topics --describe --zookeeper=zk1:2181 *',
    'topics --describe --command-property acks=1 ...', 'regex(topics --describe --zookeeper( \\S+)?)', 'regex(topics --describe --zookeeper zk1:2181)',
    'regex(topics --describe --command-property acks=1 \\S+ --topic)', 'regex(topics --describe --command-property \\S+ --topic)', 'regex(\\S+ --broker \\S+)',
    'regex(configs --describe --broker \\S+)', 'regex(topics --describe --topic \\S+)', 'regex(topics --describe --zookeeper \\S+|topics --list)', 'regex(topics --describe --zookeeper=\\S+)',
    'regex(topics --describe --zookeeper=zk1:2181 \\S+)', 'regex(topics --describe --bootstrap-server \\S+)', 'regex(topics --describe --b \\S+)']) {
    assert.deepEqual(warned([rule]).filter((warning) => warning.includes('never allows')), [], rule);
  }
  assert.equal(kafka({ allow: ['regex(topics --describe --command-property acks=1 \\S+ --topic)'] }, 'topics --describe --command-property acks=1 --topic --topic').allowed, true, 'why that rule gets no warning');
  assert.equal(kafka({ allow: ['regex(topics --describe --command-property \\S+ --topic)'] }, 'topics --describe --command-property --topic --topic').allowed, true);
  assert.equal(kafka({ allow: ['regex(\\S+ --broker \\S+)'] }, 'configs --broker 1').allowed, true);
  assert.deepEqual(kafka({ allow: ['topics --describe *'] }, 'topics --describe --zookeeper'), fixedOption('--zookeeper'), 'not named: no needs');
});

test('kafka: --broker is a whole option only for kafka-configs; elsewhere it is a start of --broker-list', () => {
  assert.deepEqual(kafka({ allow: ['log-dirs --describe --broker *'] }, 'log-dirs --describe --broker 1,2'), fixedOption('--broker', valueNeeds('--broker')));
  assert.deepEqual(kafka({ allow: ['log-dirs --describe --broker-list *'] }, 'log-dirs --describe --broker-list 1,2'), fixedOption('--broker-list', valueNeeds('--broker-list')));
  assert.equal(kafka({ allow: ['configs --describe --broker *'] }, 'configs --describe --broker 1').allowed, true);
  assert.deepEqual(kafka({ allow: ['topics --describe --consumer *'] }, 'topics --describe --consumer x'), fixedOption('--consumer', everyNeeds('--consumer')), '--consumer is whole for kafka-acls only');
  assert.deepEqual(kafka({ allow: ['topics --describe --offsets *'] }, 'topics --describe --offsets x'), fixedOption('--offsets', valueNeeds('--offsets')), '--offsets is whole for kafka-consumer-groups only');
  assert.deepEqual(kafka({ allow: ['configs --describe --authorizer *'] }, 'configs --describe --authorizer x'), fixedOption('--authorizer', everyNeeds('--authorizer')), '--authorizer is whole for kafka-acls only');
  assert.equal(kafka({ allow: ['log-dirs --describe --broker-list 1,2'] }, 'log-dirs --describe --broker-list 1,2').allowed, true);
});

test('kafka: a value glued to the option with "=" is the value: the word after it is not', () => {
  assert.equal(kafka({ allow: ['topics --describe --zookeeper=zk1:2181 *'] }, 'topics --describe --zookeeper=zk1:2181 orders').allowed, true);
  assert.equal(kafka({ allow: ['regex(topics --describe --zookeeper=zk1:2181 \\S+)'] }, 'topics --describe --zookeeper=zk1:2181 orders').allowed, true);
});

// ------------------------------------------------- round 10: everyday names per client, --formatter, every value


test('kafka: an everyday name is not exempt for a client where it is a start of a fixed option', () => {
  const reassign = (rule, input) => anyClient([rule], input);
  const rule = 'reassign-partitions --generate --topic * --broker-list 1,2';
  assert.deepEqual(reassign(rule, 'reassign-partitions --generate --topic /etc/secret.json --broker-list 1,2'), fixedOption('--topic', valueNeeds('--topic')));
  assert.deepEqual(reassign(rule.replace('--topic', '--TOPIC'), 'reassign-partitions --generate --TOPIC x.json --broker-list 1,2'), fixedOption('--TOPIC', valueNeeds('--TOPIC')));
  assert.deepEqual(reassign('regex(reassign-partitions --generate --topic \\S+ --broker-list 1,2)', 'reassign-partitions --generate --topic x.json --broker-list 1,2'), fixedOption('--topic', valueNeeds('--topic')));
  assert.equal(reassign('reassign-partitions --generate --topic move.json --broker-list 1,2', 'reassign-partitions --generate --topic move.json --broker-list 1,2').allowed, true, 'the value written out');
  assert.equal(anyClient(['console-consumer --topic *'], 'console-consumer --topic orders').allowed, true, 'still everyday for other clients');
  // The same tool run through kafka-run-class is a client ksproxy does not know: a name after --topic or --group gets no
  // leave to hold a path there, so a path that a wildcard took is refused, a plain name passes, and a written path is named.
  const runClass = 'run-class kafka.admin.ReassignPartitionsCommand --generate --topic * --broker-list 1,2';
  const viaRunClass = (allow, input) => kafka({ writes: true, allow, programs: withClients(['run-class', 'console-consumer']) }, input);
  const call = (value) => `run-class kafka.admin.ReassignPartitionsCommand --generate --topic ${value} --broker-list 1,2`;
  assert.deepEqual(viaRunClass([runClass], call('/etc/secret.json')), pathRefused('/etc/secret.json'));
  assert.deepEqual(viaRunClass([runClass], call('../x')), pathRefused('../x'));
  assert.equal(viaRunClass([runClass], call('orders')).allowed, true);
  assert.equal(viaRunClass([call('/srv/move.json')], call('/srv/move.json')).allowed, true, 'a path the rule writes is named');
  assert.deepEqual(viaRunClass(['console-consumer --group * --topic *'], 'console-consumer --group ./g --topic orders'), pathRefused('./g'));
  assert.deepEqual(viaRunClass(['console-consumer --topic=* ...'], 'console-consumer --topic=/etc/x').allowed, false);
  // The six clients of the table keep the leave: a topic name may hold a "/".
  assert.equal(kafka({ allow: ['topics --describe --topic *'] }, 'topics --describe --topic ../x').allowed, true);
  assert.deepEqual(kafkaKind.ruleWarnings(one({ writes: true, allow: [rule] })), ['allow[0]: this rule never allows anything: write the value of "--topic" in the rule']);
});

test('kafka: --formatter is an everyday name; --formatter-config and its longer starts stay fixed', () => {
  assert.equal(anyClient(['console-consumer --topic * --formatter *'], 'console-consumer --topic orders --formatter kafka.tools.DefaultMessageFormatter').allowed, true);
  assert.deepEqual(anyClient(['console-consumer --topic * --formatter-config *'], 'console-consumer --topic orders --formatter-config f.properties'), fixedOption('--formatter-config', valueNeeds('--formatter-config')));
  assert.deepEqual(anyClient(['console-consumer --topic * --formatter-c *'], 'console-consumer --topic orders --formatter-c f.properties'), fixedOption('--formatter-c', valueNeeds('--formatter-c')));
});

test('kafka: for an option that takes several values the need says that every value must be written', () => {
  const warned = (allow) => kafkaKind.ruleWarnings(one({ allow, writes: true }));
  assert.deepEqual(warned(['producer-perf-test --topic * --producer-props=acks=1 *']), ['allow[0]: this rule never allows anything: write every value of "--producer-props" in the rule']);
  assert.deepEqual(warned(['producer-perf-test --topic * --producer-props acks=1 *']), ['allow[0]: this rule never allows anything: write every value of "--producer-props" in the rule']);
  assert.deepEqual(warned(['topics --describe --Command-Property=acks=1 *']), ['allow[0]: this rule never allows anything: write every value of "--Command-Property" in the rule']);
  assert.deepEqual(anyClient(['producer-perf-test --topic * --producer-props *'], 'producer-perf-test --topic orders --producer-props a=1'), fixedOption('--producer-props', everyNeeds('--producer-props')));
});

test('command and kafka: a flag passes a regex rule when the rule names it or the pattern writes it whole, as RULES.md says', () => {
  // Written whole, though the second --a is taken by .* and not named: allowed, as on main.
  assert.equal(command(['regex(r --a .*)'], 'r --a --a').allowed, true);
  // Named by the group that the match used, though not written whole (the group may be skipped): allowed.
  assert.equal(command(['regex(r( --a)? .*)'], 'r --a x').allowed, true);
  // Neither: only a wildcard took it.
  assert.equal(command(['regex(r \\S+)'], 'r -x').allowed, false);
  assert.equal(kafka({ allow: ['regex(topics --list .*)'] }, 'topics --list --list').allowed, true);
  assert.equal(kafka({ allow: ['regex(topics( --list)? .*)'] }, 'topics --list orders').allowed, true);
  assert.equal(kafka({ allow: ['regex(topics \\S+)'] }, 'topics --list').allowed, false);
});
