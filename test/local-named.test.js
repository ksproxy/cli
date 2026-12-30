import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import localKind from '../src/kinds/local/index.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { run } from '../src/server/exec.js';
import { agentMdText } from '../src/cli/agent-md.js';
import { steady } from './steady.js';
import { tempDir } from './temp.js';

// A word that a rule writes out is named: it may hold any character but a control character, since no shell runs
// the program. Every other word is judged as before. The fixture holds the decisions of main (0.13.0) for commands
// that must be decided as before: no word that only the change opens is named in them. One rule, a list of rules and
// an empty list, on five setups.
const BASE = JSON.parse(fs.readFileSync(new URL('./fixtures/local-base-decisions.json', import.meta.url), 'utf8'));

let base;
let cwd;
let env;
let savedHome;

before(() => {
  savedHome = process.env.HOME;
  base = fs.realpathSync(tempDir('ks-nw-'));
  cwd = path.join(base, 'work');
  fs.mkdirSync(path.join(cwd, 'sub'), { recursive: true });
  fs.mkdirSync(path.join(cwd, 'docs'), { recursive: true });
  fs.writeFileSync(path.join(cwd, 'a.txt'), 'a\n');
  fs.writeFileSync(path.join(cwd, 'app.log'), 'error\n');
  fs.writeFileSync(path.join(cwd, 'docs', 'a.md'), 'a\n');
  fs.writeFileSync(path.join(cwd, '.env'), 'X=1\n');
  fs.writeFileSync(path.join(cwd, 'keep.txt'), 'k\n');
  fs.writeFileSync(path.join(base, 'outside.txt'), 'o\n');
  fs.symlinkSync(path.join(base, 'outside.txt'), path.join(cwd, 'link'));
  fs.symlinkSync(path.join(base, 'nothing'), path.join(cwd, 'dangling'));
  fs.mkdirSync(path.join(base, 'home'));
  process.env.HOME = path.join(base, 'home');
  fs.mkdirSync(path.join(base, 'st'));
  fs.symlinkSync(path.join(base, 'st'), path.join(cwd, 'stlink'));
  env = { KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg') };
});

after(() => {
  if (savedHome === undefined) delete process.env.HOME;
  else process.env.HOME = savedHome;
  fs.rmSync(base, { recursive: true, force: true });
});

// The session form of a target: a programs list without review is listedPrograms there.
function sessionTarget(allow, extra = {}) {
  const t = {
    kind: 'local', name: 'infra', cwd, allow, protected: [], protect: ['keep.txt'], ...extra,
  };
  if (t.programs && !t.review) {
    t.listedPrograms = t.programs;
    delete t.programs;
  }
  return t;
}

const decide = (command, allow, extra) => steady(() => localKind.decide(sessionTarget(allow, extra), command, env));

function allowed(command, allow, argv, extra) {
  const d = decide(command, allow, extra);
  assert.equal(d.allowed, true, `${command}: ${d.reason}`);
  assert.deepEqual(d.argv, argv);
  return d;
}

function refused(command, allow, short, extra) {
  const d = decide(command, allow, extra);
  assert.equal(d.allowed, false, command);
  assert.equal(d.short, short, `${command}: ${d.reason}`);
  return d;
}

// The texts of the programs list that said "always" end with "no rule of this target names it" now.
const reworded = (reason) => reason
  ?.replace('so -f and --file are always refused', 'so -f and --file are refused: no rule of this target names it')
  .replace(', so it is always refused', ': no rule of this target names it')
  .replace(/ is not allowed: this target/, ' is refused: this target')
  .replace('command may not start with', 'command must not start with')
  .replace('is a link that cannot be resolved', 'is a link that could not be resolved')
  .replaceAll('are off limits', 'are refused')
  .replace('only matches those. Flags and', 'only matches those; flags and') ?? null;
// An argument, a program, a script and an option stand in quotes now. These put the quotes into the old text, so that
// the whole reason is compared byte for byte.
const VERBS = '(?:contains "\\.\\."|goes through a link|points outside|is a link|is, lies|is outside|is not a plain|names a file|starts with "~"|is neither|could not be examined|cannot be examined|holds ":"|is not a plain relative)';
const quoted = (text) => text
  ?.replace(new RegExp(`(the argument )([^"].*?)( ${VERBS})`, 'g'), '$1"$2"$3')
  .replace(/(the program )(\S+?)( is not one)/g, '$1"$2"$3')
  .replace(/(the sed script )(.+?)( (?:runs|uses|reads|writes|could|has|holds|is))/g, '$1"$2"$3')
  .replace(/(the option )(\S+)( of )(\S+?)(?=[ :,]|$)/g, '$1"$2"$3"$4"')
  .replace(/(must start with )([^,"]+?)(, the program)/g, '$1"$2"$3')
  .replace(/(which )([^ "]+)( can read as)/g, '$1"$2"$3') ?? null;
// The short of a refused character said "not allowed" there.
const rewordedShort = (short) => short?.replace(/^(character .+) not allowed$/, '$1 refused') ?? null;

test('never wider: with no named argument every decision is the one of main, under * ... regex, lists and programs', () => {
  assert.equal(BASE.length, 2000);
  for (const [extra, allow, command, ok, short, reason, argv, notReviewed, unmatched] of BASE) {
    const d = decide(command, allow, extra);
    const got = [d.allowed, d.short ?? null, d.reason ?? null, d.argv ?? null, d.notReviewed ?? null, d.unmatched ?? null];
    const want = [ok, rewordedShort(short), quoted(reworded(reason)), argv, quoted(reworded(notReviewed)), unmatched];
    assert.deepEqual(got, want, `${JSON.stringify(extra)} ${JSON.stringify(allow)} | ${command}`);
  }
});

test('never wider: "any" is still not a usable allowlist and still an inventory error', () => {
  for (const command of ['cat a.txt', 'cat "a"', 'cat -n', 'cat .env']) {
    assert.deepEqual(decide(command, 'any'), {
      allowed: false, reason: 'this local target has no usable allowlist', short: 'allowlist is empty',
    });
  }
  assert.throws(() => validateInventory({ local: [{ name: 'infra', cwd: '/srv/infra', allow: 'any' }] }), {
    message: 'local "infra": allow: "any" is not supported for local targets; list the commands',
  });
});

test('a regex rule allows the flags it writes out', () => {
  const d = allowed('git log --oneline', ['regex(git log --oneline)'], ['git', 'log', '--oneline']);
  assert.equal(d.rule, 'regex(git log --oneline)');
  allowed('cat -n a.txt', ['regex(cat -n a\\.txt)'], ['cat', '-n', 'a.txt']);
  allowed('git log --format=%H', ['regex(git log --format=%H)'], ['git', 'log', '--format=%H']);
});

test('a regex rule allows a secret-looking name it writes out, and \\S+ does not', () => {
  allowed('cat .env', ['regex(cat \\.env)'], ['cat', '.env']);
  allowed('cat .env', ['regex(cat (\\.env|a\\.txt))'], ['cat', '.env']);
  const d = refused('cat .env', ['regex(cat \\S+)'], 'secret file');
  assert.equal(d.reason, 'the argument ".env" names a file or folder that usually holds secrets');
  refused('cat .env', ['regex(cat .*)'], 'secret file');
  // A word that touches an open part of the pattern, also through the brackets of a group, is not named.
  refused('cat .env', ['regex(cat (\\.env)?\\S*)'], 'secret file');
  // A space that may be missing after the word counts as nothing, so .env touches the open part after it.
  refused('cat .env', ['regex(cat \\.env ?.*)'], 'secret file');
});

test('a word is written only when it stands alone in the pattern', () => {
  for (const rule of ['regex(cat \\S*\\.env)', 'regex(cat \\.env.*)', 'regex(cat \\.env\\S*)', 'regex(cat [a-z]*\\.env)',
    'regex(cat x*\\.env)', 'regex(cat (\\.env)\\S*)', 'regex(cat (?:\\.env).*)', 'regex(cat (\\S*)\\.env)']) {
    const d = refused('cat .env', [rule], 'secret file');
    assert.equal(d.reason, 'the argument ".env" names a file or folder that usually holds secrets', rule);
  }
  for (const rule of ['regex(cat \\.env)', 'regex(cat (\\.env|notes))', 'regex(cat (\\.env)?)']) {
    assert.equal(allowed('cat .env', [rule], ['cat', '.env']).rule, rule);
  }
  // A local rule must start with the program and a space or the end, so regex(cat( \.env)?) names .env but is not a
  // usable local rule: an inventory error, and never used from an edited session.
  assert.throws(() => validateInventory({ local: [{ name: 'infra', cwd: '/srv/infra', allow: ['regex(cat( \\.env)?)'] }] }), {
    message: 'local "infra": allow[0]: a regex rule of a local target must start with the program name',
  });
  refused('cat .env', ['regex(cat( \\.env)?)'], 'not on allowlist');
});

// A word is named only where the pattern writes it: one that another part of the pattern matched is not.
test('a word that the pattern writes in another alternative is not named', () => {
  refused('cat .env', ['regex(git show \\.env|cat \\S+)'], 'not the rule program');
  // Waits for the fix of matchNamed on the base: today the pattern holds ".env" written out, so it is named.
  refused('cat .env', ['regex(cat \\.env x|cat \\S+)'], 'secret file');
  allowed('cat .env x', ['regex(cat \\.env x|cat \\S+)'], ['cat', '.env', 'x']);
});

test('a written word of a regex rule still keeps to the folder, protect, ksproxy files and paths', () => {
  refused('cat /etc/hosts', ['regex(cat /etc/hosts)'], 'outside the folder');
  refused('cat link', ['regex(cat link)'], 'outside the folder');
  refused('cat ../outside.txt', ['regex(cat \\.\\./outside\\.txt)'], 'contains ".."');
  refused('cat dangling', ['regex(cat dangling)'], 'unresolvable link');
  refused('cat keep.txt', ['regex(cat keep\\.txt)'], 'protected path');
  refused('cat stlink', ['regex(cat stlink)'], 'ksproxy files');
  refused('cat a.txt', ['regex(cat a\\.txt)'], 'outside paths', { paths: ['docs'] });
  allowed('cat docs/a.md', ['regex(cat docs/a\\.md)'], ['cat', 'docs/a.md'], { paths: ['docs'] });
  refused(`cat ${'a'.repeat(513)}`, [`regex(cat ${'a'.repeat(513)})`], 'argument too long');
});

test('a regex rule judges each word that it does not write out as before', () => {
  const d = refused('cat -n a.txt', ['regex(cat -\\S+ a\\.txt)'], 'not a plain argument');
  assert.equal(d.reason, 'the argument "-n" is not a plain name or path; a wildcard in a local rule only matches those; flags and anything else must be written into the rule literally');
  allowed('cat -n a.txt', ['regex(cat -n [a-z.]+)'], ['cat', '-n', 'a.txt']);
  refused('cat -n .env', ['regex(cat -n \\S+)'], 'secret file');
  refused('cat -n /etc/hosts', ['regex(cat -n \\S+)'], 'not a plain argument');
  allowed('git log --oneline', ['regex(git log (--oneline)?)'], ['git', 'log', '--oneline']);
  refused('git log --oneline', ['regex(git log -\\S+)'], 'not a plain argument');
});

test('a word rule allows a word with characters outside the plain set when it writes the word', () => {
  allowed('grep -E error|warn app.log', ['grep -E error|warn app.log'], ['grep', '-E', 'error|warn', 'app.log']);
  allowed('grep -E error|warn app.log', ['grep -E error|warn *'], ['grep', '-E', 'error|warn', 'app.log']);
  allowed('echo "a" $HOME ~ a;b', ['echo "a" $HOME ~ a;b'], ['echo', '"a"', '$HOME', '~', 'a;b']);
  allowed('grep -E error|warn app.log', ['regex(grep -E error\\|warn app\\.log)'], ['grep', '-E', 'error|warn', 'app.log']);
});

test('a quote in a word that a wildcard matched is refused as before', () => {
  const quote = 'character """ is refused: this target only accepts plain commands made of letters, digits and _ @ % + = : , . / - (no quotes, pipes, redirects or shell syntax)';
  for (const allow of [['grep ...'], ['regex(grep .*)'], ['grep -E error|warn *'], ['grep -E error|warn ...']]) {
    const d = refused('grep -E app.log "app.log"', allow, 'character """ refused');
    assert.equal(d.reason, quote);
    assert.equal(d.argv, undefined);
  }
  // With nothing named, the first bad character of the command is shown, as before. A rule that names the "|" shows
  // the quote that it does not name, when it is the first rule that matches.
  for (const allow of [['grep ...'], ['regex(grep .*)'], ['grep ...', 'grep -E error|warn *']]) {
    refused('grep -E error|warn "app.log"', allow, 'character "|" refused');
  }
  for (const allow of [['grep -E error|warn *'], ['grep -E error|warn ...'], ['grep -E error|warn *', 'grep ...']]) {
    assert.equal(refused('grep -E error|warn "app.log"', allow, 'character """ refused').reason, quote);
  }
  refused('grep error|warn app.log', ['grep ...'], 'character "|" refused');
  refused('grep error|warn app.log', ['grep error|warn'], 'character "|" refused');
});

test('a word with a bad character is named only at the place that the rule writes it', () => {
  refused('grep app.log error|warn', ['grep error|warn *'], 'character "|" refused');
  refused('grep error|warn error|warn', ['grep error|warn *'], 'character "|" refused');
  allowed('grep error|warn error|warn', ['grep error|warn error|warn'], ['grep', 'error|warn', 'error|warn']);
});

test('a control character is refused even in a word that a rule writes', () => {
  refused('printf a\u0007b', ['printf a\u0007b'], 'character U+0007 refused');
  refused('printf a\u0085b', ['printf ...'], 'character U+0085 refused');
});

test('a bad character that no rule allows is never sent to the reviewer or to the programs list', () => {
  const d = refused('cat "a"', ['ls'], 'character """ refused', { review: true, programs: ['cat'] });
  assert.deepEqual(Object.keys(d).sort(), ['allowed', 'reason', 'short']);
  refused('cat "docs/a.md"', ['ls'], 'character """ refused', { paths: ['docs'], programs: ['cat'] });
  refused('-cat a.txt', ['ls'], 'starts with "-"', { review: true, programs: ['cat'] });
});

test('when a rule names the bad word but refuses another word, its own reason is shown', () => {
  const d = refused('grep error|warn ../outside.txt', ['grep error|warn *'], 'contains ".."');
  assert.equal(d.reason, 'the argument "../outside.txt" contains ".."');
  refused('grep error|warn -n', ['grep error|warn ...'], 'not a plain argument');
  allowed('grep error|warn a.txt', ['grep error|warn ../x', 'grep error|warn *'], ['grep', 'error|warn', 'a.txt']);
});

test('the programs list and the review still see plain commands as before', () => {
  allowed('cat docs/a.md', ['ls'], ['cat', 'docs/a.md'], { paths: ['docs'], programs: ['cat'] });
  const d = decide('cat a.txt', ['ls'], { review: true, programs: ['cat'] });
  assert.equal(d.allowed, false);
  assert.equal(d.unmatched, true);
  assert.deepEqual(d.argv, ['cat', 'a.txt']);
});

test('a named word reaches the program as it is, with no shell between', async () => {
  const script = 'process.stdout.write(JSON.stringify(process.argv.slice(1)))';
  const rule = `${process.execPath} -e ${script} a;b "c" $HOME *`;
  const t = sessionTarget([rule], { path: '/usr/bin:/bin' });
  const decision = steady(() => localKind.decide(t, `${process.execPath} -e ${script} a;b "c" $HOME a.txt`, env));
  assert.equal(decision.allowed, true, decision.reason);
  const spec = localKind.command(t, decision, { env, session: { targets: [t] } });
  const r = await run(spec.program, spec.args, { ...spec.options, timeoutMs: 20000, maxBytes: 65536 });
  assert.deepEqual(JSON.parse(r.stdout), ['a;b', '"c"', '$HOME', 'a.txt']);
});

test('the agent is told that a word written in a rule may hold other characters, and which options a rule opens', () => {
  const text = agentMdText({ targets: [{ ...sessionTarget(['grep -E error|warn *']), state: 'up', description: '' }] });
  assert.ok(text.includes('no shell runs it. Only a word that an allowed command above writes out, at that place, may hold other characters, and it is passed to the program as it is.'));
  assert.ok(text.includes('A word that a `regex(...)` rule writes out may be a flag, hold other characters or name a file that usually holds secrets, but the word and each value it carries (each part between `= : @ , + %`, the text after each of them, and the tails of a short flag such as `-ofile`) must not start with `~` and must still pass the checks of the next lines; every other word that it matches is checked as a wildcard word.'));
  const listed = agentMdText({ targets: [{ ...sessionTarget(['ls'], { paths: ['docs'], programs: ['tar'] }), state: 'up', description: '' }] });
  assert.ok(listed.includes('- Unless a command above writes them out, these options are refused, also inside a group of short flags'));
});

test('a written word of a regex rule is checked whole and by each value it carries', () => {
  const stops = [
    ['cat --file=stlink/x', 'regex(cat --file=stlink/x)', 'ksproxy files', "ksproxy's own files are refused"],
    ['cat a=keep.txt', 'regex(cat a=keep\\.txt)', 'protected path', 'the argument "keep.txt" is, lies inside or contains a path this target protects'],
    ['cat --x=../a', 'regex(cat --x=\\.\\./a)', 'contains ".."', 'the argument "../a" contains ".."'],
    ['cat -f/etc/hosts', 'regex(cat -f/etc/hosts)', 'outside the folder', 'the argument "/etc/hosts" points outside this target\'s folder'],
    ['cat --file=/etc/hosts', 'regex(cat --file=/etc/hosts)', 'outside the folder', 'the argument "/etc/hosts" points outside this target\'s folder'],
    ['cat -flink', 'regex(cat -flink)', 'outside the folder', 'the argument "link" points outside this target\'s folder'],
    ['cat x=a=dangling', 'regex(cat x=a=dangling)', 'unresolvable link', 'the argument "dangling" is a link that could not be resolved'],
  ];
  for (const [command, rule, short, reason] of stops) {
    assert.equal(refused(command, [rule], short).reason, reason, command);
  }
  allowed('cat --file=a.txt', ['regex(cat --file=a\\.txt)'], ['cat', '--file=a.txt']);
  allowed('cat -n5 a.txt', ['regex(cat -n5 a\\.txt)'], ['cat', '-n5', 'a.txt']);
  allowed('cat --env=.env', ['regex(cat --env=\\.env)'], ['cat', '--env=.env']);
  // A word rule skips every check of its literal, as before.
  allowed('cat --file=stlink/x', ['cat --file=stlink/x'], ['cat', '--file=stlink/x']);
  allowed('cat a=keep.txt', ['cat a=keep.txt'], ['cat', 'a=keep.txt']);
});

test('with paths, each value of a written word that is a path must lie inside them', () => {
  const extra = { paths: ['docs'] };
  allowed('cat --file=docs/a.md', ['regex(cat --file=docs/a\\.md)'], ['cat', '--file=docs/a.md'], extra);
  // A value glued to a short flag is checked with every tail of the flag, as for a listed program: give it as its own
  // word.
  const glued = refused('cat -fdocs/a.md', ['regex(cat -fdocs/a\\.md)'], 'outside the folder', extra);
  assert.equal(glued.reason, 'the argument "/a.md" points outside this target\'s folder');
  refused('cat --file=a.txt', ['regex(cat --file=a\\.txt)'], 'outside paths', extra);
  refused('cat x=a.txt', ['regex(cat x=a\\.txt)'], 'outside paths', extra);
  refused('cat -fsub', ['regex(cat -fsub)'], 'outside paths', extra);
});

test('a written word is cut at every separator, and each part is checked as a path', () => {
  const stops = [
    ['cat --x=a,keep.txt', 'regex(cat --x=a,keep\\.txt)', 'protected path', 'the argument "keep.txt" is, lies inside or contains a path this target protects'],
    ['cat --x=a:stlink', 'regex(cat --x=a:stlink)', 'ksproxy files', "ksproxy's own files are refused"],
    ['cat a:stlink', 'regex(cat a:stlink)', 'ksproxy files', "ksproxy's own files are refused"],
    ['cat a@stlink', 'regex(cat a@stlink)', 'ksproxy files', "ksproxy's own files are refused"],
    ['cat x+stlink', 'regex(cat x\\+stlink)', 'ksproxy files', "ksproxy's own files are refused"],
    ['cat x%stlink', 'regex(cat x%stlink)', 'ksproxy files', "ksproxy's own files are refused"],
    ['cat --a=stlink=c', 'regex(cat --a=stlink=c)', 'ksproxy files', "ksproxy's own files are refused"],
    ['cat --x=a:/etc/hosts', 'regex(cat --x=a:/etc/hosts)', 'outside the folder', 'the argument "/etc/hosts" points outside this target\'s folder'],
  ];
  for (const [command, rule, short, reason] of stops) {
    assert.equal(refused(command, [rule], short).reason, reason, command);
  }
  // A word rule skips every check of its literal, as before.
  allowed('cat --x=a,keep.txt', ['cat --x=a,keep.txt'], ['cat', '--x=a,keep.txt']);
  allowed('cat a@stlink', ['cat a@stlink'], ['cat', 'a@stlink']);
});

test('an empty part of a written word is not a path, and "." is the folder', () => {
  allowed('cut -d= -f1 a.txt', ['regex(cut -d= -f1 a\\.txt)'], ['cut', '-d=', '-f1', 'a.txt']);
  allowed('git log --format=', ['regex(git log --format=)'], ['git', 'log', '--format=']);
  allowed('cat a=', ['regex(cat a=)'], ['cat', 'a=']);
  allowed('cat -=', ['regex(cat -=)'], ['cat', '-=']);
  allowed('cat a,,b', ['regex(cat a,,b)'], ['cat', 'a,,b']);
  // "." is the folder itself, which a protect entry inside it is in, as for a listed program.
  const d = refused('cut -d. -f1 a.txt', ['regex(cut -d\\. -f1 a\\.txt)'], 'protected path');
  assert.equal(d.reason, 'the argument "." is, lies inside or contains a path this target protects');
  allowed('cut -d. -f1 a.txt', ['cut -d. -f1 a.txt'], ['cut', '-d.', '-f1', 'a.txt']);
  const outside = refused('cut -d. -f1 docs/a.md', ['regex(cut -d\\. -f1 docs/a\\.md)'], 'outside paths', { protect: undefined, paths: ['docs'] });
  assert.equal(outside.reason, 'the argument "." is outside the paths this target allows: docs');
});

test('two alternatives that each write one of two words do not add up', () => {
  // The first way names -n and leaves .env to \S+; the second names .env and leaves -n to \S+. Each is refused.
  const d = refused('cat -n .env', ['regex(cat -n \\S+|cat \\S+ \\.env)'], 'secret file');
  assert.equal(d.reason, 'the argument ".env" names a file or folder that usually holds secrets');
  refused('cat -n .env', ['regex(cat \\S+ \\.env|cat -n \\S+)'], 'secret file');
  refused('cat -n .env', ['regex(cat \\S+ \\.env)'], 'not a plain argument');
  allowed('cat -n .env', ['regex(cat -n \\.env|cat \\S+)'], ['cat', '-n', '.env']);
  allowed('cat -n .env', ['regex(cat -n \\S+|cat -n \\.env)'], ['cat', '-n', '.env']);
  allowed('grep -E a|b x.log', ['regex(grep -E \\S+ x\\.log|grep -E a\\|b \\S+)'], ['grep', '-E', 'a|b', 'x.log']);
  // Every way of a rule is tried: here the first way names a.txt and leaves -n to \S+, the second names -n.
  allowed('cat a.txt -n', ['regex(cat \\S+ -n|cat a\\.txt \\S+)'], ['cat', 'a.txt', '-n']);
  allowed('cat a.txt -n', ['regex(cat a\\.txt \\S+|cat \\S+ -n)'], ['cat', 'a.txt', '-n']);
});

test('a word that a fixed-width wildcard took is not named', () => {
  refused('git show --oneline', ['regex(git log --oneline|git show --\\w{6}e)'], 'not a plain argument');
  refused('cat -n .env', ['regex(cat \\.env|cat -n \\.\\w\\wv)'], 'secret file');
});

test('a written value glued to a short flag that holds "/" is refused, and the ways out', () => {
  assert.equal(refused('sed -es/a/b/ a.txt', ['regex(sed -es/a/b/ a\\.txt)'], 'outside the folder').reason,
    'the argument "/a/b/" points outside this target\'s folder');
  refused('grep -e/api/ a.txt', ['regex(grep -e/api/ a\\.txt)'], 'outside the folder');
  allowed('sed -e s/a/b/ a.txt', ['regex(sed -e s/a/b/ a\\.txt)'], ['sed', '-e', 's/a/b/', 'a.txt']);
  allowed('sed -es/a/b/ a.txt', ['sed -es/a/b/ *'], ['sed', '-es/a/b/', 'a.txt']);
});

test('a written word or value that starts with "~" is refused, since a program may read it as the home folder', () => {
  const home = 'the argument "~/.ksproxy/x" starts with "~", which a program may read as the home folder of the user; write the path out in full, or use a word rule';
  assert.equal(refused('cat ~/.ksproxy/x', ['regex(cat ~/\\.ksproxy/x)'], 'home folder').reason, home);
  const git = 'git -c core.excludesFile=~/.config/ksproxy/inventory.json check-ignore -v --no-index a.txt';
  const d = refused(git, ['regex(git -c core\\.excludesFile=~/\\.config/ksproxy/inventory\\.json check-ignore -v --no-index a\\.txt)'], 'home folder');
  assert.equal(d.reason, 'the argument "~/.config/ksproxy/inventory.json" starts with "~", which a program may read as the home folder of the user; write the path out in full, or use a word rule');
  for (const [command, rule] of [['cat ~', 'regex(cat ~)'], ['cat -f~/x', 'regex(cat -f~/x)'], ['cat a:~x', 'regex(cat a:~x)'], ['cat --a=b,~', 'regex(cat --a=b,~)']]) {
    refused(command, [rule], 'home folder');
  }
  allowed('cat a~b', ['regex(cat a~b)'], ['cat', 'a~b']);
  // A word rule skips every check of its literal, as before.
  allowed('cat ~/.ksproxy/x', ['cat ~/.ksproxy/x'], ['cat', '~/.ksproxy/x']);
});

test('the text after each separator of a written word is checked as a path', () => {
  const link = path.join(cwd, 'x:y');
  fs.symlinkSync(path.join(base, 'st'), link);
  try {
    refused('cat --f=x:y', ['regex(cat --f=x:y)'], 'ksproxy files');
    refused('cat a,x:y', ['regex(cat a,x:y)'], 'ksproxy files');
    allowed('cat x:y', ['cat x:y'], ['cat', 'x:y']);
  } finally {
    fs.rmSync(link);
  }
});

test('a written word is cut at each separator on its own, and every part is checked', () => {
  for (const sep of [':', '@', ',', '+', '%', '=']) {
    const word = `a${sep}b${sep}stlink${sep}c`;
    const written = word.replaceAll('+', '\\+');
    refused(`cat ${word}`, [`regex(cat ${written})`], 'ksproxy files');
    refused(`cat --o=${word}`, [`regex(cat --o=${written})`], 'ksproxy files');
  }
});
