import test from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import fs from 'node:fs';
import {
  AllowError, checkRawSshCommand, decide as decideWords, tokenizeSshCommand,
} from '../src/rules/allowlist.js';
import { run } from '../src/server/exec.js';
import { validateInventory } from '../src/inventory/inventory.js';
import sshKind from '../src/kinds/ssh/index.js';
import { zshEqualsWord } from '../src/kinds/ssh/master.js';
import { steady } from './steady.js';
import { tempDir } from './temp.js';

// A word that a rule of an ssh target names is sent as the owner wrote it; every other word of the agent stays plain.

const decide = (...args) => steady(() => sshKind.decide(...args));
const JUMP = 'ssh deploy@192.0.2.20';
const PREFIX = 'ssh -T -e none -o BatchMode=yes -o ConnectTimeout=10 deploy@192.0.2.20 --';
const NEEDS_INIT = 'a word with characters other than letters, digits and _ @ % + = : , . / - needs "init" on a target with jumps, '
  + 'for example "init": ["sh"], because each server on the way would read it';
const LIMIT = { timeout: 30000 };

test('the pipe of a rule: ps aux | grep * allows ps aux | grep java, sent as the words joined by single spaces', () => {
  const t = { allow: ['ps aux | grep *'] };
  assert.deepEqual(decide(t, 'ps aux | grep java'), { allowed: true, rule: 'ps aux | grep *', command: 'ps aux | grep java' });
  assert.deepEqual(decide(t, 'ps  aux\t|  grep java '), { allowed: true, rule: 'ps aux | grep *', command: 'ps aux | grep java' });
  // The word of the agent stays plain.
  assert.equal(decide(t, 'ps aux | grep a|sh').short, 'character "|" not allowed');
  assert.equal(decide(t, 'ps aux | grep java;id').short, 'character ";" not allowed');
  assert.equal(decide(t, "ps aux | grep 'java'").short, 'character "\'" not allowed');
  assert.equal(decide(t, 'ps aux | grep $HOME').short, 'character "$" not allowed');
  // The pipe of the agent where the rule has none.
  assert.equal(decide({ allow: ['ps aux ...'] }, 'ps aux | sh').short, 'character "|" not allowed');
});

test("grep -E 'error|warn' app.log is allowed only as the rule writes it", () => {
  const rule = "grep -E 'error|warn' app.log";
  const t = { allow: [rule] };
  assert.deepEqual(decide(t, rule), { allowed: true, rule, command: rule });
  for (const command of [
    'grep -E "error|warn" app.log', "grep -E 'error|warn;id' app.log", "grep -E 'error|warn' /etc/shadow",
    "grep -E 'error|warn' app.log ; reboot", "grep -E 'error|warn' app.log|sh",
  ]) {
    const d = decide(t, command);
    assert.equal(d.allowed, false, command);
  }
  assert.equal(decide(t, 'grep -E "error|warn" app.log').short, 'character """ not allowed');
  // No rule matches, so no word is named: the quote is refused as today, and no reviewer would see it.
  assert.deepEqual(decide(t, "grep -E 'error|warn' /etc/shadow"), {
    allowed: false,
    reason: 'character "\'" is not allowed: this target only accepts plain commands made of letters, digits and _ @ % + = : , . / - (no quotes, pipes, redirects or shell syntax)',
    short: 'character "\'" not allowed',
  });
  assert.equal(decide(t, 'grep -c x app.log').unmatched, true);
});

test('ps aux ; reboot is refused under ps aux ... and under regex(ps .*), as a fixed refusal', () => {
  for (const rule of ['ps aux ...', 'regex(ps .*)', 'regex(ps aux.*)', 'ps *', 'ps * * *']) {
    assert.deepEqual(decide({ allow: [rule] }, 'ps aux ; reboot'), {
      allowed: false,
      reason: 'character ";" is not allowed: this target only accepts plain commands made of letters, digits and _ @ % + = : , . / - (no quotes, pipes, redirects or shell syntax)',
      short: 'character ";" not allowed',
    }, rule);
  }
});

test('a regex rule names a word that it writes out, only at the place where it writes it', () => {
  const t = { allow: ['regex(ps aux \\| grep [a-z]+)', 'regex(ps aux \\| grep .*)'] };
  assert.deepEqual(decide(t, 'ps aux | grep java'), { allowed: true, rule: 'regex(ps aux \\| grep [a-z]+)', command: 'ps aux | grep java' });
  // The second | stands where .* matched: the pattern writes a | but not there.
  assert.equal(decide(t, 'ps aux | grep x | sh').short, 'character "|" not allowed');
  assert.equal(decide({ allow: ['regex(ps aux \\| grep .*)'] }, 'ps aux | grep | sh').short, 'character "|" not allowed');
  // A word written in one branch is not named where .* of another branch matched it.
  assert.equal(decide({ allow: ['regex(ps aux \\| grep \\S+|ls .*)'] }, 'ls |').short, 'character "|" not allowed');
  // A class that happens to take the character does not write it.
  assert.equal(decide({ allow: ['regex(ps [a-z|;]+)'] }, 'ps ;').short, 'character ";" not allowed');
  // Written with the backslash: \; writes ;
  assert.deepEqual(decide({ allow: ['regex(echo a \\; echo b)'] }, 'echo a ; echo b'), {
    allowed: true, rule: 'regex(echo a \\; echo b)', command: 'echo a ; echo b',
  });
  // Written in a group that may be left out, and the group was taken: named where it stands.
  assert.deepEqual(decide({ allow: ['regex(echo a( \\; echo b)?)'] }, 'echo a ; echo b'), {
    allowed: true, rule: 'regex(echo a( \\; echo b)?)', command: 'echo a ; echo b',
  });
  assert.equal(decide({ allow: ['regex(echo a( \\; echo b)?)'] }, 'echo a ; echo ;').short, 'character ";" not allowed');
});

test('a regex rule names a word only where the written place of the pattern matched it, through the shared matchNamed', () => {
  const refusedFor = (rule, command) => decide({ allow: [rule] }, command).short;
  // The second | stands where \W, a class, [;&] or . matched: not written out there.
  assert.equal(refusedFor('regex(ps aux \\| grep \\w+ \\W .*)', 'ps aux | grep x | sh'), 'character "|" not allowed');
  assert.equal(refusedFor('regex(ps aux \\| grep \\w+ [^a-z0-9] .*)', 'ps aux | grep x | sh'), 'character "|" not allowed');
  assert.equal(refusedFor('regex(echo \\& [;&])', 'echo & &'), 'character "&" not allowed');
  assert.equal(refusedFor('regex(echo \\; .)', 'echo ; ;'), 'character ";" not allowed');
  // || is written where it stands and x is plain: allowed. A | where . matched is not named, but here the first
  // branch writes it at that very place, so echo || | is allowed too; with ; there it is refused.
  const pipes = 'regex(echo \\|\\| \\||echo \\|\\| .)';
  assert.deepEqual(decide({ allow: [pipes] }, 'echo || x'), { allowed: true, rule: pipes, command: 'echo || x' });
  assert.deepEqual(decide({ allow: [pipes] }, 'echo || |'), { allowed: true, rule: pipes, command: 'echo || |' });
  assert.equal(refusedFor(pipes, 'echo || ;'), 'character ";" not allowed');
  assert.equal(refusedFor('regex(echo \\|\\| .)', 'echo || |'), 'character "|" not allowed');
  // Written out in full in one branch: named, though \w+ of the other branch would take a plain word there.
  assert.deepEqual(decide({ allow: ['regex(echo \\w+|echo \\;)'] }, 'echo ;'), {
    allowed: true, rule: 'regex(echo \\w+|echo \\;)', command: 'echo ;',
  });
  const grep = 'regex(ps aux \\| grep \\S+)';
  assert.deepEqual(decide({ allow: [grep] }, 'ps aux | grep x'), { allowed: true, rule: grep, command: 'ps aux | grep x' });
  assert.equal(refusedFor(grep, 'ps aux | grep $(reboot)'), 'character "$" not allowed');
  assert.equal(refusedFor(grep, 'ps aux | grep ;'), 'character ";" not allowed');
});

test('two words that are not plain: named only when one alternative writes both of them', () => {
  const refusedFor = (rule, command) => decide({ allow: [rule] }, command).short;
  // Each way names one of the two words; the refusal is that of the first way, for the word it leaves unnamed.
  assert.equal(refusedFor('regex(echo \\; \\S+|echo \\S+ \\|)', 'echo ; |'), 'character "|" not allowed');
  assert.equal(refusedFor('regex(ps aux \\| grep \\S+ \\S+|ps aux \\S+ grep \\S+ \\;)', 'ps aux | grep x ;'), 'character ";" not allowed');
  const both = 'regex(echo \\; \\||echo \\S+ \\S+)';
  assert.deepEqual(decide({ allow: [both] }, 'echo ; |'), { allowed: true, rule: both, command: 'echo ; |' });
});

test('a word that touches an open part of the pattern is not named: regex(-.*) refuses the word - as before', () => {
  assert.deepEqual(decide({ allow: ['regex(-.*)'] }, '-'), { allowed: false, reason: 'command may not start with "-"', short: 'starts with "-"' });
  assert.equal(decide({ allow: [String.raw`regex(echo a\;.*)`] }, 'echo a;x').short, 'character ";" not allowed');
  // A space that may be missing is no space: the ; touches what follows, so it is not named, also on an init target.
  assert.equal(decide({ allow: [String.raw`regex(echo \; ?.*)`], init: ['sh'] }, 'echo ;').short, 'character ";" not allowed');
  assert.equal(decide({ allow: [String.raw`regex(echo \; ?.*)`], init: ['sh'] }, 'echo ; x').short, 'character ";" not allowed');
});

test('a quote, a dollar, a backslash or a tilde in a word of the agent is refused', () => {
  const t = { allow: ['cat *', 'echo ...'] };
  for (const [command, ch] of [['cat "x"', '"'], ["cat 'x'", "'"], ['echo $PATH', '$'], ['echo a\\b', '\\'], ['cat ~/x', '~'], ['echo `id`', '`']]) {
    assert.equal(decide(t, command).short, `character "${ch}" not allowed`, command);
  }
});

test('a named first word that starts with "-" and a named word that zsh may rewrite pass', () => {
  assert.deepEqual(decide({ allow: ['-h'] }, '-h'), { allowed: true, rule: '-h', command: '-h' });
  assert.equal(decide({ allow: ['* -h'] }, '-x -h').short, 'starts with "-"');
  const t = { allow: ['test * == b'], init: ['sh'] };
  assert.deepEqual(decide(t, 'test a == b'), { allowed: true, rule: 'test * == b', command: 'test a == b' });
  assert.equal(decide(t, 'test == == b').short, 'unsafe "=" word');
  assert.equal(decide({ ...t, jumps: [JUMP] }, 'test =ls == b').reason, 'a word may not start with "=" or contain "==" or ":=" on a target with jumps');
  assert.deepEqual(decide({ ...t, jumps: [JUMP] }, 'test a == b'), {
    allowed: true, rule: 'test * == b', command: 'test a == b', prefix: PREFIX,
  });
});

test('a later rule may name what an earlier matching rule leaves unnamed', () => {
  const t = { allow: ['echo *', 'echo \\*'] };
  assert.deepEqual(decide(t, 'echo *'), { allowed: true, rule: 'echo \\*', command: 'echo *' });
  assert.equal(decide({ allow: ['echo *'] }, 'echo *').short, 'character "*" not allowed');
});

test('on a target with jumps and without init a regex rule cannot name a word with shell syntax', () => {
  const t = { allow: ['regex(ps aux \\| grep \\S+)'], jumps: [JUMP] };
  assert.deepEqual(decide(t, 'ps aux | grep java'), { allowed: false, reason: NEEDS_INIT, short: 'needs init' });
  // A rule that names it on a session target that was changed by hand: refused at the call in the same way.
  assert.deepEqual(decide({ allow: ['ps aux | grep *'], jumps: [JUMP] }, 'ps aux | grep java'), { allowed: false, reason: NEEDS_INIT, short: 'needs init' });
  // With init the command goes to one shell on standard input.
  assert.deepEqual(decide({ ...t, init: ['sh'] }, 'ps aux | grep java'), {
    allowed: true, rule: 'regex(ps aux \\| grep \\S+)', command: 'ps aux | grep java', prefix: PREFIX,
  });
  // A plain command still goes through.
  assert.deepEqual(decide({ allow: ['regex(ps aux)'], jumps: [JUMP] }, 'ps aux'), {
    allowed: true, rule: 'regex(ps aux)', command: 'ps aux', prefix: PREFIX,
  });
});

test('the inventory: a word rule that is not plain on a target with jumps and without init loads, with a warning', () => {
  const entry = (extra) => ({ ssh: [{ name: 'app1', host: 'bastion1', jumps: [JUMP], allow: ['uptime', 'ps aux | grep *'], ...extra }] });
  const warnings = (raw) => sshKind.ruleWarnings(validateInventory(raw).ssh[0]);
  assert.deepEqual(warnings(entry({})), [`allow[1]: this rule never allows anything: ${NEEDS_INIT}`]);
  for (const rule of ['echo \\*', 'cat ~/x', "grep 'a'", 'ls \u00e9']) {
    assert.deepEqual(warnings(entry({ allow: ['uptime', rule] })), [`allow[1]: this rule never allows anything: ${NEEDS_INIT}`], rule);
  }
  // *, ... and plain words: no warning; with init, and without jumps, no warning either.
  assert.deepEqual(warnings(entry({ allow: ['ps *', 'ps ...', 'regex(ps aux)'] })), []);
  assert.deepEqual(warnings(entry({ init: ['sh'] })), []);
  assert.deepEqual(warnings({ ssh: [{ name: 'app1', host: 'bastion1', allow: ['ps aux | grep *'] }] }), []);
});

test('the inventory: a regex rule that writes a word that is not plain, on a target with jumps and without init, gets a warning', () => {
  const t = (allow, extra = {}) => ({ allow, jumps: [JUMP], ...extra });
  const WARN = (n) => `allow[${n}]: a command with characters other than letters, digits and _ @ % + = : , . / - that this rule allows `
    + 'is refused on a target with jumps without "init"; add "init", for example "init": ["sh"], because each server on the way would read it';
  for (const rule of ['regex(ps aux \\| grep .*)', 'regex(echo a;b)', 'regex(echo \\$HOME)', "regex(grep 'x' f)", 'regex(echo \\*)', 'regex(echo \u00e9)', 'regex(a\\]b)']) {
    assert.deepEqual(sshKind.ruleWarnings(t([rule])), [WARN(0)], rule);
  }
  // Regex syntax, escaped plain characters and classes write no such word.
  for (const rule of ['regex(ps .*)', 'regex(ps (aux|-ef) [;|&]+ \\S+)', 'regex(ls \\-l a\\.b \\d+ \\w\\x3b)', 'regex(a{1,2}$|^b?)', 'regex(ps [\\];|]+ x)',
    'regex((?<x>ps) aux)', 'regex((?:ps|ls) (?i:aux))', 'regex(echo a\\ b)',
    // Patterns in which the shared check names nothing: a lookaround, \b, \B, a backreference, the flag m.
    'regex(ps(?! aux).*)', 'regex(ps(?<=p)s)', 'regex(ps(?=;).*)', 'regex(echo \\; \\b.*)', 'regex(echo \\; \\B.*)',
    'regex((a) \\1 \\;)', 'regex((?<n>a) \\k<n> \\;)', 'regex((?m:echo \\;))', 'regex((?im-s:echo \\;))']) {
    // A backreference also gets the slow-pattern warning of every kind; only that one may be there.
    assert.deepEqual(sshKind.ruleWarnings(t([rule])).filter((w) => !w.endsWith('this pattern can be very slow on some inputs')), [], rule);
  }
  assert.deepEqual(sshKind.ruleWarnings(t(['regex((a) \\1 \\;)'])), ['allow[0]: this pattern can be very slow on some inputs']);
  // Each row: the pattern, and whether it warns. The warning follows namedInPattern of src/rules/allowlist.js for each
  // word of the pattern that is not plain. String.raw keeps the backslash: the pattern really holds \; and \|.
  const rows = [
    // A word that touches an open part, or a quantifier, is not written: no warning.
    [String.raw`regex(echo a\;.*)`, false], [String.raw`regex(echo \;?)`, false], [String.raw`regex(echo x(\;|y))`, false],
    [String.raw`regex(echo \; ?.*)`, false],
    // A group that may repeat, with the word alone in it and no space inside: no warning.
    [String.raw`regex(echo (\;)+ x)`, false], [String.raw`regex(echo (\;){2} x)`, false], [String.raw`regex(echo (\;){0,} x)`, false],
    [String.raw`regex(echo (\;)* x)`, false],
    // A lookbehind: nothing is named in the pattern.
    [String.raw`regex(echo (?<=o) \;)`, false],
    // A word in a group that may be skipped, or that matches at most once, stands alone.
    [String.raw`regex(echo a( \; echo b)?)`, true], [String.raw`regex(echo (\;){1} x)`, true], [String.raw`regex(echo (\;){0,1} x)`, true],
    [String.raw`regex(echo (\;)?? x)`, true], [String.raw`regex(echo (x|\;) y)`, true], [String.raw`regex(echo (?:\;|x)|ls)`, true],
    [String.raw`regex(^\; x$)`, true],
    // Next to a group that matches at most once.
    [String.raw`regex((?:sudo )?\$\(id\))`, true], [String.raw`regex(df -h \|( sort)?)`, true],
    [String.raw`regex((?:ls|ps aux) \|( grep \S+)?)`, true], [String.raw`regex(echo (?:x |y )\;)`, true],
    [String.raw`regex(echo \;( x)?)`, true], [String.raw`regex(echo (\;|x)( y)?)`, true],
    // Inside a group that may repeat, with the space inside the group.
    [String.raw`regex(echo( \;)+)`, true], [String.raw`regex(echo(?: \;){2})`, true], [String.raw`regex(a( \S+ \|)+)`, true],
    [String.raw`regex(a( \;| \|)+ \S+)`, true],
    // A bare dot writes a dot: the word a.; stands alone.
    [String.raw`regex(a.\;)`, true], [String.raw`regex(echo .\; x)`, true],
    // The base has a place for ; here, though no command of single spaces gets it named: it warns, as the base says.
    [String.raw`regex(echo (\;){0})`, true], [String.raw`regex(echo ( \;)?)`, true],
    // Escapes that are a letter, a digit or a space, a class, a quantifier: they cut the word and write nothing.
    [String.raw`regex(echo \S\;)`, false], [String.raw`regex(echo \x3b\;)`, false], [String.raw`regex(echo \ \;)`, false],
    [String.raw`regex(echo [a]\;)`, false], [String.raw`regex(echo a{2}\;)`, false],
  ];
  for (const [rule, warns] of rows) {
    // The slow-pattern warning of every kind may come too (for (?:ls|ps aux) \|( grep \S+)?); only ours is looked at.
    const ours = sshKind.ruleWarnings(t([rule])).filter((w) => !w.endsWith('this pattern can be very slow on some inputs'));
    assert.deepEqual(ours, warns ? [WARN(0)] : [], rule);
  }
  assert.deepEqual(sshKind.ruleWarnings(t(['regex(a\\|b)'], { init: ['sh'] })), []);
  assert.deepEqual(sshKind.ruleWarnings({ allow: ['regex(a\\|b)'] }), []);
  assert.deepEqual(sshKind.ruleWarnings({ allow: 'any' }), []);
});

test('a line break, a carriage return, a vertical tab or a form feed in a word rule cuts it: no warning, and it works', () => {
  for (const ch of ['\n', '\r', '\v', '\f']) {
    const rule = `echo a${ch}b`;
    assert.deepEqual(sshKind.ruleWarnings({ allow: [rule] }), [], JSON.stringify(rule));
    assert.deepEqual(decide({ allow: [rule] }, 'echo a b'), { allowed: true, rule, command: 'echo a b' });
  }
  assert.deepEqual(sshKind.ruleWarnings({ allow: ['echo a\u0085b'] }), [
    'allow[0]: this rule never allows anything: it holds a control character, and a command with a control character is refused',
  ]);
});

test('a word rule that holds a control character never allows anything: a warning, at start and check', () => {
  const rule = 'echo \u001b[31m';
  assert.deepEqual(sshKind.ruleWarnings({ allow: ['uptime', rule] }), [
    'allow[1]: this rule never allows anything: it holds a control character, and a command with a control character is refused',
  ]);
  assert.equal(decide({ allow: [rule] }, 'echo \u001b[31m').short, 'character U+001B not allowed');
  // With jumps and without init the control character is the reason that counts.
  assert.deepEqual(sshKind.ruleWarnings({ allow: [rule], jumps: [JUMP] }), [
    'allow[0]: this rule never allows anything: it holds a control character, and a command with a control character is refused',
  ]);
  // The slow-pattern warnings of every kind stay.
  assert.deepEqual(sshKind.ruleWarnings({ allow: ['regex((a+)+)'] }).length, 1);
});

test('with init the standard input holds the pipe of the rule after the other entries', () => {
  const t = {
    name: 'web1', host: 'web1.example.com', allow: ['ps aux | grep *'], init: ['sudo su', 'cd /var/log'], jumps: [JUMP],
  };
  const d = decide(t, 'ps aux | grep java');
  const spec = sshKind.command(t, d, { dir: '/s/session', env: { PATH: '/usr/bin' } });
  assert.deepEqual(spec.args, ['-F', '/s/session/ssh_config', '-T', 'web1', '--', `${PREFIX} sudo su`]);
  assert.equal(spec.options.input, 'cd /var/log && ps aux | grep java\n');
  assert.deepEqual(sshKind.checkExtra(t, d), [
    `sent to web1: ${PREFIX} sudo su`, 'on its standard input: cd /var/log && ps aux | grep java',
  ]);
});

test('with a real shell: the output is that of the pipe, without init and with init', LIMIT, async () => {
  const shSsh = fileURLToPath(new URL('./fixtures/sh-ssh.js', import.meta.url));
  const dir = fs.realpathSync(tempDir('ks-sn-'));
  const env = { ...process.env, KSPROXY_SSH: shSsh };
  for (const init of [undefined, ['sh']]) {
    const t = { name: 'web1', allow: ['echo * | tr a-z A-Z'], ...(init ? { init } : {}) };
    const d = decide(t, 'echo hello | tr a-z A-Z');
    assert.equal(d.allowed, true);
    const spec = sshKind.command(t, d, { dir, env });
    const r = await run(spec.program, spec.args, { ...spec.options, timeoutMs: 10000 });
    assert.equal(r.exitCode, 0, r.stderr);
    assert.equal(r.stdout, 'HELLO\n');
  }
});

// Never wider: for a command in which no word is named, the decision is that of the base commit, built here from the
// helpers that the base commit used and that are unchanged.
function baseDecide(target, input) {
  const jumped = target.jumps !== undefined;
  const init = target.init !== undefined;
  if ((jumped || init) && target.allow === 'any') return 'any refused';
  try {
    if (target.allow === 'any') return { allowed: true, rule: 'any', command: checkRawSshCommand(input) };
    const tokens = tokenizeSshCommand(input);
    if ((jumped || init) && tokens.some(zshEqualsWord)) {
      return {
        allowed: false,
        reason: `a word may not start with "=" or contain "==" or ":=" on a target with ${jumped ? 'jumps' : 'init'}`,
        short: 'unsafe "=" word',
      };
    }
    const d = decideWords(tokens, target.allow);
    return d.allowed ? { allowed: true, rule: d.rule, command: tokens.join(' ') } : d;
  } catch (err) {
    if (err instanceof AllowError) return { allowed: false, reason: err.message, short: err.short };
    throw err;
  }
}

const WIDE_RULES = [['ps *'], ['ps ...'], ['ps * ...'], ['regex(.*)'], ['regex(ps .*)'], ['regex(ps \\S+)'], ['regex(\\S+ \\S+)'], 'any'];
const NOT_PLAIN = [';', '|', '&', '$', '`', '(', ')', '{', '}', '<', '>', '*', '?', '[', ']', '!', '#', '~', '\\', "'", '"', 'é', ' '];
const COMMANDS = [
  ...NOT_PLAIN.flatMap((c) => [`ps a${c}b`, `ps ${c}`, `ps x ${c} y`]),
  '-x', '-ps aux', 'ps =x', 'ps x==y', 'ps a:=b', '=ps', '', '   ', `ps ${'a'.repeat(4100)}`, 'ps a\nb', 'ps a\u0007b', 'ps \u0085',
  'ps ok', 'ps a b c',
];
const SETUPS = [{}, { jumps: [JUMP] }, { init: ['sh'] }, { jumps: [JUMP], init: ['sh'] }];

test('never wider: under *, ..., regex(.*), a regex with \\S+ and "any" every built-in refusal decides as on the base commit', () => {
  let compared = 0;
  for (const allow of WIDE_RULES) {
    for (const setup of SETUPS) {
      const t = { allow, ...setup };
      for (const command of COMMANDS) {
        const base = steady(() => baseDecide(t, command));
        const now = decide(t, command);
        if (base === 'any refused') {
          assert.equal(now.short, 'allowlist is "any"');
          continue;
        }
        const { prefix, argv, ...shown } = now;
        assert.deepEqual(shown, base, `${JSON.stringify(allow)} ${JSON.stringify(setup)} ${JSON.stringify(command)}`);
        compared += 1;
      }
    }
  }
  assert.ok(compared > 1000);
});

test('AGENT.md: a target whose rules may name a word that is not plain says so; the others keep the old line', () => {
  const PLAIN = '- A command is plain words only: letters, digits and `_ @ % + = : , . / -`. No quotes, pipes, redirects, variables or other shell syntax.';
  const NAMED = '- A word of a command that no rule writes out is plain: letters, digits and `_ @ % + = : , . / -`. '
    + 'Quotes, pipes, redirects and other shell syntax pass only in a word that a rule writes, at the place where it writes it; '
    + 'the words are sent joined by single spaces.';
  const lines = (t) => sshKind.agentSection({ name: 'web1', description: '', ...t }).split('\n');
  for (const t of [{ allow: ['uptime', 'ps * ...'] }, { allow: [] }, { allow: ['ps aux | grep *'], jumps: [JUMP] }, { allow: ['regex(ps)'], jumps: [JUMP] }]) {
    assert.ok(lines(t).includes(PLAIN), JSON.stringify(t));
    assert.ok(!lines(t).includes(NAMED), JSON.stringify(t));
  }
  for (const t of [{ allow: ['uptime', 'ps aux | grep *'] }, { allow: ['regex(ps)'] }, { allow: ['echo \\*'], jumps: [JUMP], init: ['sh'] }]) {
    assert.ok(lines(t).includes(NAMED), JSON.stringify(t));
    assert.ok(!lines(t).includes(PLAIN), JSON.stringify(t));
    assert.ok(lines(t).some((line) => line.startsWith('- `*` in a rule matches')), JSON.stringify(t));
  }
  assert.ok(!lines({ allow: 'any' }).some((line) => line === PLAIN || line === NAMED));
});

test('the warnings of a large regex rule: 1000 distinct parts and the same part 1000 times give the right answer', () => {
  const t = (parts) => ({ allow: [`regex(${parts.join(' ')})`], jumps: [JUMP] });
  const WARN = 'allow[0]: a command with characters other than letters, digits and _ @ % + = : , . / - that this rule allows '
    + 'is refused on a target with jumps without "init"; add "init", for example "init": ["sh"], because each server on the way would read it';
  const many = (make) => Array.from({ length: 1000 }, (_, i) => make(i));
  // A word that touches an open part is never named: no warning.
  assert.deepEqual(sshKind.ruleWarnings(t(many((i) => String.raw`\S\;${i}`))), []);
  assert.deepEqual(sshKind.ruleWarnings(t(many(() => String.raw`\S\;0`))), []);
  // A word that stands alone is named: the warning, once.
  assert.deepEqual(sshKind.ruleWarnings(t(many((i) => String.raw`echo \;${i}`))), [WARN]);
  // (The same word at 1000 places is past the 64 places that src/rules/allowlist.js reads in one alternative, so it is
  // not named there: 20 places are.)
  assert.deepEqual(sshKind.ruleWarnings(t(many(() => String.raw`echo \;0`).slice(0, 20))), [WARN]);
  // The one word that stands alone comes last among words that do not.
  assert.deepEqual(sshKind.ruleWarnings(t([...many((i) => String.raw`\S\;${i}`), String.raw`\;x`])), [WARN]);
});
