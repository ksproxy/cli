import test from 'node:test';
import vm from 'node:vm';
import assert from 'node:assert/strict';
import {
  AllowError, decide, decideNamed, fieldWarnings, isRegexRule, matchNamed, matchRuleDetail, matchWords, plainWordsRefusal, regexSource,
  namedInPattern, namingReadings, ruleSample, runWays, splitCommand, tokenizeSshCommand, withCaseGroups, writtenInPattern,
} from '../src/rules/allowlist.js';
import commandKind from '../src/kinds/command/index.js';
import { steady } from './steady.js';

// A test whose rules hold a group such as (?i:, which Node.js 24 refuses: it tests the reading of the rule on every
// Node.js, with that check off.
const caseTest = (name, fn) => test(name, () => withCaseGroups(fn));

// The base matcher: decide with a matcher that needs every flag named by one way of matchNamed. The command kind
// itself also lets a flag pass that the pattern writes whole, as 0.13.0 does, so where the naming
// names nothing (a fired guard, a rule too long or too open) it still allows what main allows. The tests of the base
// behaviour of the naming use this matcher, so that they test the naming and not the flag rule of a kind.
function baseMatcher(words, rule) {
  if (isRegexRule(rule)) {
    const source = regexSource(rule);
    const flag = (word) => word.startsWith('-');
    if (!words.every((word) => !flag(word) || writtenInPattern(word, source))) {
      matchRuleDetail(words, rule);
      return false;
    }
    for (let way = 0, named = matchNamed(words, rule); named !== null; way += 1, named = matchNamed(words, rule, way)) {
      if (words.every((word, i) => !flag(word) || named[i])) return true;
    }
    return false;
  }
  const detail = matchRuleDetail(words, rule);
  return detail !== null && detail.rest.every((word) => !word.startsWith('-'));
}
const baseCommand = (allow, input) => ({ ...decide(tokenizeSshCommand(input), allow, baseMatcher), argv: tokenizeSshCommand(input) });

const SLOW = 'regex(get .*.*.*.*.*.*.*.*.*.*.*.*x)';
const SLOW_ARGS = ['get', 'a'.repeat(995)];

// Runs fn with a clock by which naming call number n takes late[n - 1] ms, when that is given, whatever it really
// takes: [what fn gives, the time limit of each naming call].
function withLateClock(late, fn) {
  const original = vm.Script.prototype.runInContext;
  const now = performance.now.bind(performance);
  const calls = [];
  let moved = 0;
  performance.now = () => now() + moved;
  vm.Script.prototype.runInContext = function runInContext(context, options) {
    if (context.jobs === null) return original.call(this, context, options);
    calls.push(options.timeout);
    const started = performance.now();
    try {
      return original.call(this, context, options);
    } finally {
      const took = late[calls.length - 1];
      if (took !== undefined) moved += took - (performance.now() - started);
    }
  };
  try {
    return [fn(), calls];
  } finally {
    vm.Script.prototype.runInContext = original;
    delete performance.now;
  }
}

test('matchWords gives the indexes of the arguments that a literal token or \\* matched', () => {
  const rows = [
    [['get', 'pods'], ['get', 'pods'], { star: [], rest: [], literal: [0, 1] }],
    [['get', 'web1'], ['get', '*'], { star: ['web1'], rest: [], literal: [0] }],
    [['select', '*', 'from', 'orders'], ['select', '\\*', 'from', 'orders'], { star: [], rest: [], literal: [0, 1, 2, 3] }],
    [['logs', 'web1', '-f', 'x'], ['logs', '*', '...'], { star: ['web1'], rest: ['-f', 'x'], literal: [0] }],
    [['logs'], ['logs', '...'], { star: [], rest: [], literal: [0] }],
    [['a', 'b'], ['...'], { star: [], rest: ['a', 'b'], literal: [] }],
    [['*', 'x'], ['*', '*'], { star: ['*', 'x'], rest: [], literal: [] }],
    [['get', 'pods'], ['get', 'nodes'], null],
    [['get', '-A'], ['get', '*'], null],
    [['get', 'x'], ['get', '\\*'], null],
    [['get'], ['get', 'pods'], null],
  ];
  for (const [args, tokens, expected] of rows) {
    assert.deepEqual(matchWords(args, tokens), expected, `${args.join(' ')} vs ${tokens.join(' ')}`);
  }
});

test('matchRuleDetail keeps its result without literal', () => {
  assert.deepEqual(matchRuleDetail(['get', 'web1'], 'get *'), { star: ['web1'], rest: [] });
  assert.deepEqual(matchRuleDetail(['get'], 'regex(get)'), { star: [], rest: [], regex: true });
  assert.equal(matchRuleDetail(['put'], 'get *'), null);
});

test('writtenInPattern: a whole word written out, as itself or with its regex characters escaped', () => {
  const written = [
    ['-x', 'r -x'], ['-x', '^r -x$'], ['-y', 'r (-x|-y)'], ['-x', 'r (?:-x|-y) \\d+'], ['-q', '-q|r -q'],
    ['logs.old', 'tail logs.old'], ['logs.old', 'tail logs\\.old'], ['$out', 'echo \\$out'], ['$out', '\\$out'],
    ['--tag=v1.2', 'run --tag=v1\\.2'], ['a+b', 'x a\\+b'], ['a|b', 'x (a\\|b)'], ['a\\b', 'x a\\\\b'], ['-d', 'r \\-d'],
    ['(x)', 'f \\(x\\)'], ['--force', 'r (?= --force) --force'], ['--force', 'r( --force){1}( \\S+)*'],
  ];
  for (const [word, source] of written) assert.equal(writtenInPattern(word, source), true, `${word} in ${source}`);
  const notWritten = [
    ['-x', 'r -xy'], ['-x', 'r a-x'], ['-x', 'r( -x)?'], ['--force', 'r(?: --force){0,3}( \\S+)*'],
    ['--force', 'r (?!--force)\\S+'], ['--force', 'r(?= --force) \\S+'], ['--force', 'r(?<! --force) \\S+'],
    ['$out', 'echo $out'], ['a+b', 'x a+b'], ['a|b', 'x a|b'], ['a\\b', 'x a\\b'], ['d', 'r \\d'], ['n', 'r \\n'],
    ['x', 'f \\(x\\)'], ['', 'a |b'], ['', ''], ['-x', ''], ['logs.old', 'tail logs\\.'], ['ab', 'a\\b'],
  ];
  for (const [word, source] of notWritten) assert.equal(writtenInPattern(word, source), false, `${word} in ${source}`);
});

test('the command kind allows a flag that its regex rule writes with an escaped regex character', () => {
  const allowed = (rule, input) => steady(() => commandKind.decide({ args: [], allow: [rule] }, input)).allowed;
  assert.equal(allowed('regex(run --tag=v1\\.2)', 'run --tag=v1.2'), true);
  assert.equal(allowed('regex(run --tag=v1.2)', 'run --tag=v1.2'), true);
  assert.equal(allowed('regex(run --tag=v1\\.\\d)', 'run --tag=v1.2'), false);
  assert.equal(allowed('regex(r --level=a\\+)', 'r --level=a+'), true);
  assert.equal(allowed('regex(r --level=a\\+|r \\S+)', 'r --level=a+'), true, 'the place that writes the flag matched it');
  assert.equal(allowed('regex(r \\S+|r --level=a\\+)', 'r --level=a+'), true, 'the place that writes the flag can match it');
  assert.equal(allowed('regex(r -x .*)', 'r -x -x'), true, 'as on main: .* takes the second -x, which the pattern writes whole');
  assert.equal(allowed('regex(r -x .*)', 'r -x a'), true);
  assert.equal(allowed('regex(r --level=a+|r \\S+)', 'r --level=a+'), false, 'an unescaped + is a repeat, so the flag is not written');
});

test('writtenInPattern: not in a class, not in a group with an empty alternative, not after an escaped boundary', () => {
  const notWritten = [
    ['--force', '[ --force ]'], ['--force', '[^ --force ]'], ['--force', '[(--force)]'], ['--force', '[a (--force) b]'],
    ['--force', '(--force|)'], ['--force', '(|--force)'], ['--force', '(a||--force)'], ['--force', 'x (?:|--force)'],
    ['--force', 'x\\(--force'], ['--force', 'x\\|--force'], ['--force', '\\^--force'], ['--force', 'x\\(?:--force'],
    ['--force', 'x\\\\\\(--force'], ['--force', 'x (?i:|--force)'], ['--force', 'x (?<n>--force|)'], ['-x', ')( -x)?'],
    ['..', 'cat ..'], ['.', 'cd .'], ['...', 'x ...'], ['..', 'cat \\..'],
  ];
  for (const [word, source] of notWritten) assert.equal(writtenInPattern(word, source), false, `${word} in ${source}`);
  const written = [
    ['--force', '[a] --force'], ['--force', '(a|--force)'], ['--force', '(a|(|b)|--force)'], ['--force', 'x\\\\(--force)'],
    ['--force', '[\\]] --force'], ['..', 'cat \\.\\.'], ['.', 'cd \\.'], ['logs.old', 'x logs.old'], ['a.b', 'x a\\.b'],
  ];
  for (const [word, source] of written) assert.equal(writtenInPattern(word, source), true, `${word} in ${source}`);
});

// The ways of naming of a rule against a command, as strings of T and F, way 0 first.
function ways(command, rule) {
  const args = command.split(' ');
  const out = [];
  for (let way = 0; ; way += 1) {
    const named = matchNamed(args, rule, way);
    if (named === null) return out;
    out.push(named.map((n) => (n ? 'T' : 'F')).join(' '));
  }
}

caseTest('matchNamed: a regex rule names a word only when the pattern cannot match without the place that writes it', () => {
  const rows = [
    ['report --list', 'regex(report --list|report .*)', ['T T']],
    ['report --list', 'regex(report .*|report --list)', ['T T']],
    ['report --other', 'regex(report --list|report .*)', ['T F']],
    ['report --other', 'regex(report .*|report --list)', ['T F']],
    ['ls ls', 'regex(ls .*|ls ls)', ['T T']],
    ['ls ls', 'regex(ls .*)', ['T F']],
    ['x --force', 'regex(x (--force|[a-z-]+e))', ['T T']],
    ['x --force', 'regex(x ([a-z-]+e|--force))', ['T T']],
    ['report --force', 'regex(get --force|report --for.e)', ['T F']],
    ['report --force', 'regex(get --force|report -.force)', ['T F']],
    ['report --force', 'regex(get --force|report (--forc|--for.)e)', ['T F']],
    ['report --raw', 'regex(get --raw|report .{4}[^a])', ['T F']],
    ['report -z', 'regex(get -z|report -[^a])', ['T F']],
    ['report -a', 'regex(get -a|report -[^b])', ['T F']],
    ['x --force', 'regex(x --forc[b-e]|x --force y)', ['T F']],
    ['y --', 'regex(x --|y .{2})', ['T F']],
    ['ls /', 'regex(cat /|ls .)', ['T F']],
    ['ls ..', 'regex(cat \\.\\.|ls ..)', ['T F']],
    ['cat -', 'regex(cat \\-|cat .)', ['T T']],
    ['y @', 'regex(x @|y .)', ['T F']],
    ['report --raw --raw', 'regex(get --raw|report (\\S+) \\1)', ['F F F']],
    ['report --raw --raw', 'regex(get --raw|report (?<w>\\S+) \\k<w>)', ['F F F']],
    ['report --force', 'regex(get --force|report (?i:--FORCE))', ['T F']],
    ['report --FORCE', 'regex(report (?i:--FORCE)|report \\S+)', ['T T']],
    ['report --force', 'regex(report ((--force))(?i:x)?|report .*)', ['T F']],
    ['report --force', 'regex(report ((--force))(?i: x)?|report .*)', ['T T']],
    ['report --force', 'regex(report (?s:.+)|report --force)', ['T T']],
    ['report --force', 'regex(report (?m:$)(--force)|report .*)', ['F F']],
    ['report --force', 'regex(report (?im-s:$)(--force)|report .*)', ['F F']],
    ['topics --delete --topic orders', 'regex(topics (?m:$)(--delete) --topic orders|topics .* --topic orders)', ['F F F F']],
    ['ps aux | grep x | sh', 'regex(ps aux \\| grep \\w+ \\W .*)', ['T T T T F F F']],
    ['ps aux | grep x | sh', 'regex(ps aux \\| grep \\w+ [^a-z0-9] .*)', ['T T T T F F F']],
    ['echo & &', 'regex(echo \\& [;&])', ['T T F']],
    ['echo ; ;', 'regex(echo \; .)', ['T T F']],
    ['echo || |', 'regex(echo \\|\\| \\||echo \\|\\| .)', ['T T T']],
    ['echo || x', 'regex(echo \\|\\| \\||echo \\|\\| .)', ['T T F']],
    ['echo ;', 'regex(echo \\w+|echo \;)', ['T T']],
    ['--force --force x', 'regex((?:--force )+x)', ['T T T']],
    ['x --force', 'regex(x (--force|\\b))', ['F F']],
    ['x --force', 'regex(x (--force|\\B))', ['F F']],
    ['x --force', 'regex(x (?=--)(--force))', ['F F']],
    ['ls -l -a', 'regex(ls( -l| -a)+)', ['T T T']],
    ['ls -a -l', 'regex(ls( -l| -a)+)', ['T T T']],
    ['ls -l -a', 'regex(ls( -l| -a){1,2})', ['T T T']],
    ['report --json --all web1', 'regex(report( --json| --all)+ \\S+)', ['T T T F']],
    ['report --all --json web1', 'regex(report( --json| --all)+ \\S+)', ['T T T F']],
    ['get pods -o wide -n shop', 'regex(get pods( -n \\S+| -o wide)+)', ['T T T T T F']],
    ['get pods -n shop -o wide', 'regex(get pods( -n \\S+| -o wide)+)', ['T T T F T T']],
    ['get secrets', 'regex(get secrets( -n \\S+)?)', ['T T']],
    ['exec web1 -- date', 'regex(exec web1( -- date)?)', ['T T T T']],
    ['logs web1 -f', 'regex(logs web1( -f| --tail=\\d+)*)', ['T T T']],
    ['DELETE /logs-old', 'regex(\\S+ /logs-old|DELETE \\S+)', ['F T', 'T F']],
    ['PUT /api /users /x +body', 'regex(PUT /api /\\S+ /\\S+ \\+body|\\S+ /api /users /\\S+ \\+body)', ['T T F F T', 'F T T F T']],
    ['get secrets -n shop', 'regex(get secrets .*|get \\S+ -n shop)', ['T T F F', 'T F T T']],
    ['A B', 'regex(A \\S+|\\S+ B|A B)', ['T T']],
    ['A B', 'regex(B A|\\S+ \\S+)', ['F F']],
    ['x --force y', 'regex(x [^a]+ y|x --force \\S+)', ['T F T', 'T T F']],
    ['topics --describe --topic orders --delete', 'regex(topics --delete --topic logs-old|topics --describe .*)', ['T T F F F']],
    ['get secrets -n shop', 'regex(get (pods|secrets) -n \\S+)', ['T T T F']],
    ['get pods -n secrets', 'regex(get (pods|secrets) -n \\S+)', ['T T T F']],
    ['exec web1 -- ls -la /app', 'regex(exec \\S+ -- ls .*)', ['T F T T F F']],
    ['run --tag=v1.2', 'regex(run --tag=v1\\.2)', ['T T']],
    ['--forceb x', 'regex((--force|a)b x)', ['F T']],
    ['a a', 'regex((\\S+) \\1)', ['F F']],
    ['ls ls', 'regex((?<w>ls) \\k<w>)', ['F F']],
    ['x x x', 'regex(x (\\S+) \\1)', ['F F F']],
    ['report --force x', 'regex(report .* [^ --force ])', ['T F F']],
    ['report --force', 'regex(report \\(--force|report .*)', ['T F']],
    ['cat ..', 'regex(cat ..)', ['T F']],
    ['cat ..', 'regex(cat \\.\\.)', ['T T']],
    ['a b', 'regex(\\S+ \\S+)', ['F F']],
    ['run |', 'regex(run (\\|)+)', ['T F']],
    ['k ls', 'regex(\\k ls)', ['F T']],
    ['logs.old logsXold', 'regex(logs.old logs.old)', ['T F']],
    ['x41 x', 'regex(\\x41 x|x41 \\S+)', ['T F']],
    ['aa', 'regex(a{2}|aa)', ['T']],
    ['2', 'regex(x{2}|2)', ['T']],
    ['ab', 'regex(ab+)', ['F']],
    ['ls ', 'regex(ls )', ['T F']],
  ];
  const wrong = rows.filter(([command, rule, expected]) => JSON.stringify(ways(command, rule)) !== JSON.stringify(expected))
    .map(([command, rule, expected]) => `${command} vs ${rule}: ${JSON.stringify(ways(command, rule))}, not ${JSON.stringify(expected)}`);
  assert.deepEqual(wrong, []);
  assert.equal(matchNamed(['DELETE', '/logs-old'], 'regex(\\S+ /logs-old|DELETE \\S+)', 2), null);
  // Nine alternatives, each writing one word: at most eight ways.
  const nine = Array.from({ length: 9 }, (_, i) => `w${i}`);
  const each = `regex(${nine.map((w, i) => nine.map((x, j) => (i === j ? x : '\\S+')).join(' ')).join('|')})`;
  assert.deepEqual(ways(nine.join(' '), each), nine.slice(0, 8).map((_, i) => nine.map((__, j) => (i === j ? 'T' : 'F')).join(' ')));
  assert.deepEqual(matchNamed(['a', 'a b'], 'regex(a a b)'), [true, true]);
  assert.deepEqual(matchNamed(['x', 'x'], 'regex(x x)'), [true, true]);
  assert.deepEqual(matchNamed(['a\nb', 'x'], 'regex(a\\sb x)'), [false, false], 'an argument with a newline: nothing named');
  // Places of two words that cross cannot be swapped together: each is named in a way of its own.
  assert.deepEqual([0, 1, 2].map((way) => matchNamed(['a b', 'b c'], 'regex(a b b c|a b c b c)', way)), [[true, true], null, null]);
  assert.deepEqual([0, 1, 2].map((way) => matchNamed(['a b', 'b c'], 'regex((?:a b c|a b) b c)', way)), [[true, false], [false, true], null]);
  // Inside one top-level alternative, the alternatives of a group: the greedy sets, each once.
  assert.deepEqual(ways('a b c', 'regex((?:a b \\S+|\\S+ b c))'), ['T T F', 'F T T']);
  // The count used up before the alternative that matches: nothing named.
  const long = 'a'.repeat(900);
  assert.deepEqual(matchNamed([long], `regex(${Array(1200).fill('b').join('|')}|${long})`), [false]);
  assert.deepEqual(matchNamed([long], `regex(${Array(10).fill('b').join('|')}|${long})`), [true]);
});

// Words w0, w1 and so on, or with another prefix.
const words = (count, prefix = 'w') => Array.from({ length: count }, (_, i) => `${prefix}${i}`);

test('matchNamed: each top-level alternative is named as a pattern of its own', () => {
  const rows = [
    ['get secrets', 'regex(get secrets|get [^ ]+)', ['T T']],
    ['get secrets', 'regex(get secrets|get [^ -]+)', ['T T']],
    ['x --force y', 'regex(x [^a]+ y|x --force \\S+)', ['T F T', 'T T F']],
    ['a ;', 'regex(a \;|a \\W)', ['T T']],
    ['a ;', 'regex(a \;|a [^ ]+)', ['T T']],
    ['a |', 'regex(a [|]|a \\|)', ['T T']],
    ['a b', 'regex((a|x) b|y)', ['T T']],
  ];
  const wrong = rows.filter(([command, rule, expected]) => JSON.stringify(ways(command, rule)) !== JSON.stringify(expected))
    .map(([command, rule, expected]) => `${command} vs ${rule}: ${JSON.stringify(ways(command, rule))}, not ${JSON.stringify(expected)}`);
  assert.deepEqual(wrong, []);
  // Long commands within the count: every word of one alternative, and the last word of a pattern whose all-together
  // run fails.
  const flags = ['r', ...words(35, '-w').slice(1)];
  assert.ok(matchNamed(flags, `regex(${flags.join(' ')})`).every(Boolean), 'r -w1 to -w34');
  const more = ['r', ...words(36, '-w').slice(1)];
  assert.ok(!matchNamed(more, `regex(${more.join(' ')})`).some(Boolean), 'r -w1 to -w35 is too long');
  const most = words(38);
  assert.ok(matchNamed(most, `regex(${most.join(' ')})`).every(Boolean), '38 written words');
  const args = words(25);
  const rule = `regex(\\S+ ${args.slice(1).join(' ')}|${args.slice(0, 24).join(' ')} \\S+)`;
  const last = (a, named) => (named[24] ? null : { reason: 'the last word is not named', short: 'last' });
  assert.deepEqual(steady(() => decideNamed(args, [rule], last)), { allowed: true, rule });
});

test('matchNamed: a place is a whole word of the pattern, between spaces, ends, bars and the brackets of a group', () => {
  const rows = [
    ['FLUSHDB', 'regex(.*FLUSHDB.*)', ['F']],
    ['FLUSHDB x', 'regex(.*FLUSHDB.*)', ['F F']],
    ['FLUSHDB', 'regex(.*FLUSHDB)', ['F']],
    ['FLUSHDB', 'regex(\\S*FLUSHDB)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB\\S*)', ['F']],
    ['EVAL x 0', 'regex(EVAL\\S* .*)', ['F F F']],
    ['CONFIG GET requirepass', 'regex(CONFIG GET requirepass.*)', ['T T F']],
    ['CONFIG GET requirepass', 'regex(CONFIG GET requirepass\\S*)', ['T T F']],
    ['CONFIG GET requirepass', 'regex(CONFIG GET .*requirepass)', ['T T F']],
    ['-', 'regex(-.*)', ['F']],
    ['echo ; reboot', 'regex(echo \;.* \\S+)', ['T F F']],
    ['echo ; reboot', 'regex(echo \\S*\; \\S+)', ['T F F']],
    ['echo ; x', 'regex(echo \;? \\S+)', ['T F F']],
    ['FLUSHDB x', 'regex((?:FLUSHDB )?.*)', ['T F']],
    ['EVAL x 0', 'regex((EVAL)? .*)', ['T F F']],
    ['CONFIG GET requirepass', 'regex(CONFIG GET (requirepass)?.*)', ['T T F']],
    ['CONFIG GET requirepass', 'regex(CONFIG GET (requirepass)\\S*)', ['T T F']],
    ['FLUSHDB x', 'regex((.*)FLUSHDB(.*))', ['F F']],
    ['FLUSHDB', 'regex((.*)FLUSHDB(.*))', ['F']],
    ['FLUSHDB x', 'regex(FLUSHDB\\S*.*)', ['F F']],
    ['EVAL x 0', 'regex((EVAL)\\S* .*)', ['F F F']],
    ['cat .env', 'regex(cat \\S*(\\.env)?)', ['T F']],
    ['cat .env', 'regex(cat (\\.env)\\S*)', ['T F']],
    ['cat .env', 'regex(cat (?:\\.env).*)', ['T F']],
    ['cat .env', 'regex(cat (\\S*)\\.env)', ['T F']],
    ['cat .env', 'regex(cat \\S*\\.env)', ['T F']],
    ['cat .env', 'regex(cat \\.env.*)', ['T F']],
    ['cat .env', 'regex(cat [a-z]*\\.env)', ['T F']],
    ['cat .env', 'regex(cat x*\\.env)', ['T F']],
    ['get pods', 'regex((get|describe) pods)', ['T T']],
    ['get secrets', 'regex(get (pods|secrets))', ['T T']],
    ['get secrets -n shop', 'regex(get( pods| secrets) -n shop)', ['T T T T']],
    ['run | |', 'regex(run (\\| ?)+)', ['T F F']],
    ['run | |', 'regex(run (\\| )*\\|)', ['T T T']],
    ['a', 'regex(()a)', ['T']],
    ['a', 'regex((x|)a)', ['F']],
    ['ls -l -a', 'regex(ls( -l| -a){1,})', ['T T T']],
    ['ls -l -a', 'regex(ls( -l| -a){2})', ['T T T']],
    // Not sure, so not named: a group that may repeat, with an empty alternative, is met again while it is worked out.
    ['r -x', 'regex(r( -x|)+)', ['F F']],
    ['-x r', 'regex((|-x )+r)', ['F F']],
    ['ls -l -a', 'regex(ls( -l| -a)+)', ['T T T']],
    ['get secrets', 'regex(get secrets( -n \\S+)?)', ['T T']],
    ['--force --force x', 'regex((?:--force )+x)', ['T T T']],
    ['--force --force x', 'regex((?:--force )+?x)', ['T T T']],
    ['echo a ; echo b', 'regex(echo a( \; echo b)?)', ['T T T T T']],
    ['cat .env', 'regex(cat (\\.env)?\\S*)', ['T F']],
    ['git log --oneline', 'regex(git log (--oneline)?)', ['T T T']],
    ['echo ; x', 'regex(echo (\;)? \\S+)', ['T T F']],
    ['r -x', 'regex(^r -x$)', ['T T']],
    ['r -x', 'regex(r \\-x)', ['T T']],
    ['r (x', 'regex(r \\(x)', ['T T']],
  ];
  const wrong = rows.filter(([command, rule, expected]) => JSON.stringify(ways(command, rule)) !== JSON.stringify(expected))
    .map(([command, rule, expected]) => `${command} vs ${rule}: ${JSON.stringify(ways(command, rule))}, not ${JSON.stringify(expected)}`);
  assert.deepEqual(wrong, []);
});

test('matchNamed: the naming of one rule reads at most 60,000 characters; past that it names nothing', () => {
  // 100 words written in one alternative need about 400,000: nothing is named, and a refusal says the rule is too long.
  const hundred = words(100);
  const rule = `regex(${hundred.join(' ')})`;
  assert.deepEqual(matchNamed(hundred, rule), hundred.map(() => false));
  const needsW0 = (a, named) => (named[0] ? null : { reason: 'w0 is not named', short: 'w0' });
  const decided = steady(() => decideNamed(hundred, [rule], needsW0));
  assert.equal(decided.short, 'regex rule too long');
  assert.equal(decided.reason, `w0 is not named. The rule ${rule.slice(0, 63)}… is too long or too open to name its words on this command, so it named nothing`);
  assert.deepEqual(steady(() => decideNamed(hundred, [rule], () => null)), { allowed: true, rule }, 'a check that needs nothing named allows');
  // The match runs of the alternatives count: 1200 alternatives use the count up, 10 do not.
  const long = 'a'.repeat(900);
  assert.deepEqual(matchNamed([long], `regex(${Array(1200).fill('b').join('|')}|${long})`), [false]);
  assert.deepEqual(matchNamed([long], `regex(${Array(10).fill('b').join('|')}|${long})`), [true]);
  // The scan for places counts the word at each place it tries: with a backslash in the pattern each a is one.
  const word = `${'a'.repeat(99)}b`;
  const scan = (count) => `regex((?:\\.${'a'.repeat(count)} )?${word})`;
  assert.deepEqual(matchNamed([word], scan(20)), [true]);
  assert.deepEqual(matchNamed([word], scan(2000)), [false], 'the scan uses the count up');
});

test('matchNamed: a wildcard of the same alternative that could take the word stops it, by the runs without its stand-in', () => {
  const rows = [
    ['report --force', 'regex(report [^a]+( --force)?)', ['T F']],
    ['report --force', 'regex(report (?s:.)+( --force)?)', ['T F']],
    ['x --force y', 'regex(x [^a]+ y( --force)?)', ['T F T']],
    ['topics --delete', 'regex(topics [^ ]+( --delete)?)', ['T F']],
  ];
  const wrong = rows.filter(([command, rule, expected]) => JSON.stringify(ways(command, rule)) !== JSON.stringify(expected))
    .map(([command, rule, expected]) => `${command} vs ${rule}: ${JSON.stringify(ways(command, rule))}, not ${JSON.stringify(expected)}`);
  assert.deepEqual(wrong, []);
});

test('matchNamed: a space counts as an edge only when it must be there', () => {
  const rows = [
    ['FLUSHDB', 'regex(FLUSHDB ?.*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB *.*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB {0}.*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB {0,1}.*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB ??.*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB {0,}.*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB *?.*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB(?: ?).*)', ['F']],
    ['FLUSHDB', 'regex((?:FLUSHDB|FLUSHALL) ?.*)', ['F']],
    ['FLUSHALL', 'regex((?:FLUSHDB|FLUSHALL) ?.*)', ['F']],
    ['EVAL x 0', 'regex(EVAL ?.*)', ['F F F']],
    ['CONFIG GET requirepass', 'regex(CONFIG GET requirepass ?.*)', ['T T F']],
    ['XREAD BLOCK', 'regex(XREAD BLOCK ?.*)', ['T F']],
    ['cat .env', 'regex(cat \\.env ?.*)', ['T F']],
    ['FLUSHDB', 'regex(FLUSHDB( )?.*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB(?: |).*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB( |).*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB(?:  ?)?.*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB(?: )*.*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB(?: .*)?)', ['T']],
    ['FLUSHDB x', 'regex(FLUSHDB(?: .*)?)', ['T F']],
    ['FLUSHDB', 'regex(FLUSHDB(| .*))', ['T']],
    ['CONFIG GET requirepass', 'regex(CONFIG GET requirepass ?)', ['T T T']],
    ['EVALSHA x', 'regex((?:EVAL|EVALSHA) .*)', ['T F']],
    ['FLUSHDB', 'regex(.*|FLUSHDB)', ['T']],
    ['FLUSHDB', 'regex(^ ?FLUSHDB)', ['T']],
    ['FLUSHDB', 'regex(\\S* ?FLUSHDB)', ['F']],
    ['FLUSHDB', 'regex(.* ?FLUSHDB)', ['F']],
    ['FLUSHDB', 'regex(.* *FLUSHDB)', ['F']],
    ['FLUSHDB x', 'regex(FLUSHDB +.*)', ['T F']],
    ['FLUSHDB x', 'regex(FLUSHDB {1,2}.*)', ['T F']],
    ['x FLUSHDB', 'regex(\\S+( ?)FLUSHDB)', ['F F']],
    ['FLUSHDB x', 'regex(FLUSHDB\\s.*)', ['F F']],
    ['FLUSHDB x', 'regex(FLUSHDB\\x20.*)', ['F F']],
    ['FLUSHDB x', 'regex(FLUSHDB[ ].*)', ['F F']],
    ['FLUSHDB x', 'regex(FLUSHDB\\ .*)', ['F F']],
  ];
  const wrong = rows.filter(([command, rule, expected]) => JSON.stringify(ways(command, rule)) !== JSON.stringify(expected))
    .map(([command, rule, expected]) => `${command} vs ${rule}: ${JSON.stringify(ways(command, rule))}, not ${JSON.stringify(expected)}`);
  assert.deepEqual(wrong, []);
  // The text check of the command and kafka kinds keeps its answer, and a flag that the pattern writes whole passes in
  // those kinds even when it is not named: allowed, as on main.
  assert.equal(writtenInPattern('--force', 'r --force ?.*'), true);
  assert.equal(steady(() => commandKind.decide({ args: [], allow: ['regex(r --force ?.*)'] }, 'r --force')).allowed, true);
  assert.equal(steady(() => commandKind.decide({ args: [], allow: ['regex(r --force +.*)'] }, 'r --force x')).allowed, true);
});

test('matchNamed: a group that must match is looked into, one that may be skipped also past, and an escaped edge is a character', () => {
  const rows = [
    ['FLUSHDB xy', 'regex(FLUSHDB( x)+\\S*)', ['T F']],
    ['FLUSHDB xy', 'regex(FLUSHDB( x)?\\S*)', ['F F']],
    ['ax FLUSHDB', 'regex(\\S*(x )+FLUSHDB)', ['F T']],
    ['ax FLUSHDB', 'regex(\\S*(x )?FLUSHDB)', ['F F']],
    ['x', 'regex((?:\\^)?x)', ['F']],
    ['x', 'regex(x(?:\\$)?)', ['F']],
  ];
  const wrong = rows.filter(([command, rule, expected]) => JSON.stringify(ways(command, rule)) !== JSON.stringify(expected))
    .map(([command, rule, expected]) => `${command} vs ${rule}: ${JSON.stringify(ways(command, rule))}, not ${JSON.stringify(expected)}`);
  assert.deepEqual(wrong, []);
});

test('decide and decideNamed: one time guard of 1000 ms for all the naming of one decision', () => {
  // The first naming call takes 1000 ms, as the clock says: the guard ends the naming of the decision, and no later
  // rule makes a naming call.
  const command = 'x -w -v';
  const rules = ['regex(x -w -v)', 'regex(x \\S+ -v)', 'regex(x -w \\S+)', 'regex(x (?:-w) -v)'];
  let [decided, calls] = withLateClock([1000], () => baseCommand([rules[0]], command));
  assert.equal(decided.short, 'regex rule too slow');
  assert.deepEqual(calls, [1000]);
  [decided, calls] = withLateClock([1000], () => baseCommand(rules, command));
  assert.equal(decided.short, 'regex rule too slow');
  assert.deepEqual(calls, [1000]);
  // The command kind itself lets -w and -v pass because the pattern writes them whole, as on main: allowed.
  [decided, calls] = withLateClock([1000], () => commandKind.decide({ args: [], allow: rules }, command));
  assert.equal(decided.allowed, true);
  assert.deepEqual(calls, [1000]);
  // With a fixed argument that the command repeats, the naming is needed, and the kind says that the guard fired.
  [decided] = withLateClock([1000], () => commandKind.decide({ args: ['-w'], allow: [rules[0]] }, command));
  assert.equal(decided.short, 'regex rule too slow');
  assert.equal(steady(() => commandKind.decide({ args: [], allow: rules }, command)).allowed, true, 'with a real clock');
});

test('decideNamed: a fired guard names nothing, and the decision goes on as with nothing named', () => {
  const args = ['x', 'aaa', '-w'];
  const rule = 'regex(x \\S+ -w)';
  // Before it, a rule whose first naming call takes 1000 ms, as the clock says, uses the guard of the decision up.
  const first = 'regex(x [a]+ -w)';
  const refuseFirst = (a, named, r) => (r === first ? { reason: 'not this rule', short: 'first' } : null);
  assert.deepEqual(withLateClock([1000], () => decideNamed(args, [first, rule], refuseFirst))[0], { allowed: true, rule });
  assert.deepEqual(steady(() => decideNamed(args, [rule], () => null)), { allowed: true, rule });
  const needsW = (a, named) => (named[2] ? null : { reason: '-w is not named', short: '-w' });
  assert.deepEqual(steady(() => decideNamed(args, [first, rule], needsW)), { allowed: true, rule: first }, 'with a real clock');
  const [decided] = withLateClock([1000], () => decideNamed(args, [first, rule], needsW));
  assert.equal(decided.short, 'regex rule too slow');
  assert.equal(decided.reason, `-w is not named. The rule ${first} was too slow on this command, so it named nothing`);
});

test('namedInPattern: whether the pattern has a place that spells the word standing alone, as the naming reads it', () => {
  const named = [
    ['secrets', 'get secrets( -n \\S+)?'], ['exec', 'exec( -i)? web1 -- ls'], ['token', 'create token( \\S+)?'],
    ['$(id)', '(?:sudo )?\\$\\(id\\)'], [';', 'echo a( \; echo b)?'], ['FLUSHDB', '(?:FLUSHDB )?.*'], ['b', 'a|b'],
    // The count used up before the alternative that writes the word: true, the safe side.
    ['b', `${Array(200).fill('z'.repeat(600)).join('|')}|b`], ['b', `${Array(200).fill('z'.repeat(600)).join('|')}|c`],
  ];
  const not = [
    ['secrets', 'get secrets.*'], ['secrets', 'get .*secrets'], ['secrets', 'get\\s+secrets'], ['secrets', 'get secrets ?.*'],
    ['exec', 'exec\\S* web1'], [';', 'echo a\;.*'], [';', 'echo (?<=o) \;'], ['echo', 'echo (?<=o) \;'],
    ['a\nb', 'a\\sb'], ['x', `(?:${Array(65).fill('x').join('|')})`],
  ];
  assert.deepEqual(named.filter(([word, source]) => !namedInPattern(word, source)), []);
  assert.deepEqual(not.filter(([word, source]) => namedInPattern(word, source)), []);
  // Tied to the naming: whenever a way of matchNamed names an argument, namedInPattern of it is true.
  const rows = [
    ['get secrets -n shop', 'regex(get (pods|secrets) -n \\S+)'], ['DELETE /logs-old', 'regex(\\S+ /logs-old|DELETE \\S+)'],
    ['ls -l -a', 'regex(ls( -l| -a)+)'], ['--force --force x', 'regex((?:--force )+x)'], ['echo || |', 'regex(echo \\|\\| \\||echo \\|\\| .)'],
    ['get secrets', 'regex(get secrets|get [^ ]+)'], ['x --force y', 'regex(x [^a]+ y|x --force \\S+)'], ['a ;', 'regex(a \;|a \\W)'],
    ['CONFIG GET requirepass', 'regex(CONFIG GET requirepass ?)'], ['cat .env', 'regex(cat \\.env)'], ['run --tag=v1.2', 'regex(run --tag=v1\\.2)'],
    ['a b c', 'regex((?:a b \\S+|\\S+ b c))'], ['FLUSHDB x', 'regex(FLUSHDB +.*)'], ['get pods', 'regex((get|describe) pods)'],
  ];
  const missing = [];
  for (const [command, rule] of rows) {
    const args = command.split(' ');
    for (let way = 0, vector = matchNamed(args, rule); vector !== null; way += 1, vector = matchNamed(args, rule, way)) {
      vector.forEach((n, i) => { if (n && !namedInPattern(args[i], rule.slice(6, -1))) missing.push(`${args[i]} in ${rule}`); });
    }
  }
  assert.deepEqual(missing, []);
  assert.ok(rows.every(([command, rule]) => matchNamed(command.split(' '), rule).some(Boolean)), 'each row names a word');
});

test('matchNamed: a word written more than 64 times in one alternative is not named', () => {
  const written = (count) => `regex((?:${Array(count).fill('x').join('|')}))`;
  assert.deepEqual(matchNamed(['x'], written(64)), [true]);
  assert.deepEqual(matchNamed(['x'], written(65)), [false]);
});

test('matchNamed: a naming run that is too slow names nothing, even what a run before it proved, and notes the rule', () => {
  // By the clock the match call takes 999.5 ms: the next call, of the single runs of 34 flags, gets a real time limit
  // of 1 ms and runs out of it. What the match call found is not kept: nothing is named. Each command is new, so that
  // no pattern compiled before is found again.
  const command = (first) => [first, ...dashes(34)];
  const rule = (first) => `regex(${command(first).join(' ')})`;
  const [named, calls] = withLateClock([999.5], () => matchNamed(command('slow1'), rule('slow1')));
  assert.deepEqual(named, command('slow1').map(() => false));
  assert.deepEqual(calls.slice(0, 2), [1000, 1]);
  const needsW1 = (a, named1) => (named1[1] ? null : { reason: '-w1 is not named', short: '-w1' });
  const [decided] = withLateClock([999.5], () => decideNamed(command('slow2'), [rule('slow2')], needsW1));
  assert.equal(decided.short, 'regex rule too slow');
  assert.equal(decided.reason, `-w1 is not named. The rule ${rule('slow2').slice(0, 63)}… was too slow on this command, so it named nothing`);
  const [allowed] = withLateClock([999.5], () => decideNamed(command('slow3'), [rule('slow3')], () => null));
  assert.deepEqual(allowed, { allowed: true, rule: rule('slow3') });
  assert.ok(matchNamed(command('slow4'), rule('slow4')).every(Boolean), 'with a real clock');
});

test('decideNamed: the ways of a rule are kept for each command, not for the rule alone', () => {
  const rule = 'regex(get secrets|get \\S+)';
  const seen = [];
  const match = (args, r, way) => {
    seen.push(matchNamed(['get', 'pods'], r, way));
    return matchNamed(args, r, way);
  };
  const needsSecrets = (args, named) => (named[1] ? null : { reason: 'secrets is not named', short: 'secrets' });
  assert.deepEqual(decideNamed(['get', 'secrets'], [rule], needsSecrets, match), { allowed: true, rule });
  assert.deepEqual(seen, [[true, false]]);
});

test('matchNamed: a regex rule that runs out of time is noted, and matches nothing', () => {
  assert.equal(matchNamed(SLOW_ARGS, SLOW), null);
  const outer = decideNamed(SLOW_ARGS, ['inner', SLOW], () => null, (args, r) => (r === 'inner' ? null : matchNamed(args, r)));
  assert.equal(outer.short, 'regex rule too slow');
  const y = 'y'.repeat(996);
  assert.deepEqual(matchNamed(['get', y], `regex(get ${y})`), [true, true], 'a command of 1000 characters');
});

test('matchNamed: null when the rule does not match, else whether the rule names each argument', () => {
  assert.deepEqual(matchNamed(['get', 'pods', 'web1'], 'get pods *'), [true, true, false]);
  assert.deepEqual(matchNamed(['select', '*'], 'select \\*'), [true, true]);
  assert.deepEqual(matchNamed(['logs', 'web1', '-f'], 'logs ...'), [true, false, false]);
  assert.equal(matchNamed(['get', 'nodes'], 'get pods'), null);
  assert.deepEqual(matchNamed(['run', '--tag=v1.2'], 'regex(run --tag=v1\\.2)'), [true, true]);
  assert.deepEqual(matchNamed(['run', 'web1'], 'regex(run \\S+)'), [true, false]);
  assert.deepEqual(matchNamed(['exec', 'web1'], 'regex((?:exec|logs) web\\d)'), [true, false]);
  assert.deepEqual(matchNamed(['exec', 'web1'], 'regex(exec( web1)?|exec \\S+)'), [true, true]);
  assert.equal(matchNamed(['run'], 'regex(stop)'), null);
  assert.equal(matchNamed(SLOW_ARGS, SLOW), null);
});

// A check that refuses the word "secrets" unless a rule names it.
function secretsCheck(args, named) {
  const at = args.indexOf('secrets');
  return at === -1 || named[at] ? null : { reason: 'secrets are closed: no rule of this target names it', short: 'secrets closed' };
}

test('decideNamed step 1: allow any names nothing, and the check decides', () => {
  const seen = [];
  const check = (args, named, rule) => {
    seen.push([named, rule]);
    return secretsCheck(args, named);
  };
  assert.deepEqual(decideNamed(['get', 'pods'], 'any', check), { allowed: true, rule: 'any' });
  assert.deepEqual(seen, [[[false, false], null]]);
  assert.deepEqual(decideNamed(['get', 'secrets'], 'any', check), {
    allowed: false, reason: 'secrets are closed: no rule of this target names it', short: 'secrets closed',
  });
  const needs = () => ({ reason: 'r', short: 's', needs: 'set "readOnly": false on the target', extra: 1 });
  assert.deepEqual(decideNamed(['x'], 'any', needs), { allowed: false, reason: 'r', short: 's', needs: 'set "readOnly": false on the target' });
});

test('decideNamed step 2: a rule whose check refuses is passed over, since a later rule may name the thing', () => {
  const args = ['get', 'secrets'];
  assert.deepEqual(steady(() => decideNamed(args, ['get *', 'get secrets'], secretsCheck)), { allowed: true, rule: 'get secrets' });
  assert.deepEqual(steady(() => decideNamed(args, ['get secrets', 'get *'], secretsCheck)), { allowed: true, rule: 'get secrets' });
  assert.deepEqual(steady(() => decideNamed(args, ['get pods', 'regex(get secrets)'], secretsCheck)), { allowed: true, rule: 'regex(get secrets)' });
  assert.deepEqual(steady(() => decideNamed(['get', 'pods'], ['get *'], secretsCheck)), { allowed: true, rule: 'get *' });
  const seen = [];
  const check = (_args, named, rule) => {
    seen.push([rule, named]);
    return { reason: `refused by ${rule}`, short: 'closed' };
  };
  assert.deepEqual(decideNamed(args, ['get *', 'put *', '...'], check), { allowed: false, reason: 'refused by get *', short: 'closed' });
  assert.deepEqual(seen, [['get *', [true, false]], ['...', [false, false]]], 'a rule that does not match is never checked, and no last check with nothing named');
});

test('decideNamed step 3: the first refusal, else the check with nothing named, else the refusals of decide', () => {
  const refusal = { reason: 'secrets are closed: no rule of this target names it', short: 'secrets closed' };
  assert.deepEqual(steady(() => decideNamed(['get', 'secrets'], ['get *'], secretsCheck)), { allowed: false, ...refusal });
  assert.deepEqual(steady(() => decideNamed(['get', 'secrets'], ['put *'], secretsCheck)), { allowed: false, ...refusal }, 'no rule matched: the check with nothing named, without unmatched');
  assert.deepEqual(steady(() => decideNamed(['get', 'secrets'], [], secretsCheck)), { allowed: false, ...refusal });
  const pass = () => null;
  for (const [args, allow] of [[['put', 'x'], ['get *', 'regex(list .*)']], [['put'], []], [SLOW_ARGS, [SLOW, 'put']]]) {
    const expected = decide(args, allow);
    assert.equal(expected.unmatched, true);
    assert.deepEqual(decideNamed(args, allow, pass), expected, allow.join('; '));
  }
});

test('decideNamed step 4: a regex rule that runs out of time is noted as decide notes it', () => {
  const refused = decideNamed(SLOW_ARGS, ['put', SLOW], () => null);
  assert.equal(refused.short, 'regex rule too slow');
  assert.equal(refused.unmatched, true);
  assert.ok(refused.reason.endsWith(`The rule "${SLOW}" timed out after 100 milliseconds on this command, so it was treated as not matching`), refused.reason);
  assert.deepEqual(decideNamed(SLOW_ARGS, [SLOW, 'get ...'], () => null), { allowed: true, rule: 'get ...' });
  assert.throws(() => decideNamed(SLOW_ARGS, [SLOW, 'get ...'], () => { throw new Error('boom'); }), /boom/);
});

test('an inner decision that throws gives the list of slow rules back to the outer one', () => {
  const throwing = () => {
    throw new Error('boom');
  };
  // The match of the outer decision runs an inner decision that throws, then the outer one tries a slow rule.
  const match = (args, rule) => {
    if (rule === 'inner') {
      assert.throws(() => decideNamed(['x'], ['x'], throwing), /boom/);
      assert.throws(() => decide(['x'], ['x'], throwing), /boom/);
      return null;
    }
    return matchNamed(args, rule);
  };
  const outer = decideNamed(SLOW_ARGS, ['inner', SLOW], () => null, match);
  assert.equal(outer.short, 'regex rule too slow', 'the slow rule is noted in the list of the outer decision');
  const viaDecide = decide(SLOW_ARGS, ['inner', SLOW], (args, rule) => match(args, rule) !== null);
  assert.equal(viaDecide.short, 'regex rule too slow');
});

test('decideNamed refuses a check result that is not null and not a refusal', () => {
  const text = 'decideNamed: check must give null or an object with a reason and a short text, not ';
  for (const bad of [undefined, false, 'no', {}, { reason: 'r' }, { short: 's' }, { reason: 1, short: 's' }]) {
    assert.throws(() => decideNamed(['a'], ['a'], () => bad), (err) => err instanceof TypeError && err.message.startsWith(text));
    assert.throws(() => decideNamed(['a'], 'any', () => bad), TypeError);
    assert.throws(() => decideNamed(['a'], [], () => bad), TypeError);
  }
});

test('decideNamed takes a match of the kind', () => {
  const match = (args, rule) => (rule === 'all' ? args.map(() => true) : null);
  assert.deepEqual(steady(() => decideNamed(['get', 'secrets'], ['get *', 'all'], secretsCheck, match)), { allowed: true, rule: 'all' });
  assert.equal(steady(() => decideNamed(['get', 'secrets'], ['get *'], secretsCheck, match)).short, 'secrets closed');
});

test('decideNamed tries the ways of naming of a rule in order: words a check needs together must be written by one way', () => {
  const both = (args, named) => (named[0] && named[1] ? null : { reason: 'both words must be named', short: 'both' });
  const first = (args, named) => (named[0] ? null : { reason: 'the method must be named', short: 'method' });
  const command = ['DELETE', '/logs-old'];
  assert.equal(steady(() => decideNamed(command, ['regex(\\S+ /logs-old|DELETE \\S+)'], both)).short, 'both');
  assert.deepEqual(steady(() => decideNamed(command, ['regex(DELETE /logs-old|\\S+ \\S+)'], both)), { allowed: true, rule: 'regex(DELETE /logs-old|\\S+ \\S+)' });
  // Way 1 names DELETE: the check passes there.
  assert.deepEqual(steady(() => decideNamed(command, ['regex(\\S+ /logs-old|DELETE \\S+)'], first)), { allowed: true, rule: 'regex(\\S+ /logs-old|DELETE \\S+)' });
  // Way 0 names /logs-old, and the check that needs it passes there at once.
  const second = (args, named) => (named[1] ? null : { reason: 'the path must be named', short: 'path' });
  assert.deepEqual(steady(() => decideNamed(command, ['regex(\\S+ /logs-old|DELETE \\S+)'], second)), { allowed: true, rule: 'regex(\\S+ /logs-old|DELETE \\S+)' });
  // The first refusal kept is the one of way 0 of the first rule that matches.
  const order = [];
  const named0 = (args, named) => {
    order.push(named.map((n) => (n ? 'T' : 'F')).join(' '));
    return { reason: `refused ${order.length}`, short: 'no' };
  };
  assert.equal(decideNamed(command, ['regex(\\S+ /logs-old|DELETE \\S+)'], named0).reason, 'refused 1');
  assert.deepEqual(order, ['F T', 'T F']);
  // A match of a kind that does not take the way gives the same vector again: decideNamed stops there.
  let calls = 0;
  const same = (args) => {
    calls += 1;
    return args.map(() => false);
  };
  assert.equal(decideNamed(command, ['any'], first, same).short, 'method');
  assert.equal(calls, 2);
});

function viaTokenizer(command) {
  try {
    return tokenizeSshCommand(command);
  } catch (err) {
    assert.ok(err instanceof AllowError);
    return { reason: err.message, short: err.short };
  }
}

function viaSplit(command, named = []) {
  try {
    const words = splitCommand(command);
    return plainWordsRefusal(words, named) ?? words;
  } catch (err) {
    assert.ok(err instanceof AllowError);
    return { reason: err.message, short: err.short };
  }
}

test('splitCommand and plainWordsRefusal give what tokenizeSshCommand gives when nothing is named', () => {
  const inputs = [
    'df -h', '  systemctl   status\tnginx ', '-x', ' -x', 'a -x', '-x ;', 'a;', 'a b;c', 'a "b"', "a 'b'", 'a $(b)',
    'a|b', 'a > b', 'a`b`', 'café', 'a b', 'a~b', 'a*', '', '   ', '\t', 'a\nb', 'a\rb', 'a\u0000', 'a\u007f',
    'a\u0085', '\u0001', '-x\nb', 'x'.repeat(4096), 'x'.repeat(4097), 'é'.repeat(2049), 42, null, undefined,
  ];
  for (const input of inputs) {
    assert.deepEqual(viaSplit(input), viaTokenizer(input), JSON.stringify(input));
  }
  const alphabet = ['a', '-', ' ', '\t', ';', 'é', '*', '\n', '\u0001'];
  let count = 0;
  for (const x of alphabet) {
    for (const y of alphabet) {
      for (const z of alphabet) {
        const input = `${x}${y}${z}`;
        const control = /[\u0000-\u0008\u000a-\u001f\u007f-\u009f]/.exec(input);
        const split = viaSplit(input);
        if (control === null) {
          assert.deepEqual(split, viaTokenizer(input), JSON.stringify(input));
        } else {
          assert.equal(split.short, viaTokenizer(`${control[0]}`).short, JSON.stringify(input));
          count += 1;
        }
      }
    }
  }
  assert.ok(count > 0);
});

test('splitCommand refuses a control character before the plain check, which tokenizeSshCommand finds later', () => {
  assert.equal(viaTokenizer('a; \n').short, 'character ";" refused');
  assert.equal(viaSplit('a; \n').short, 'character U+000A refused');
  assert.equal(viaSplit('a; \n', [true]).reason, viaTokenizer('\n').reason);
  assert.deepEqual(viaSplit('GET "a\tb"', [false, true, true]), ['GET', '"a', 'b"'], 'a tab is a separator');
});

test('plainWordsRefusal lets a named word through and checks the others in order', () => {
  const dash = { reason: 'command must not start with "-"', short: 'starts with "-"' };
  assert.equal(plainWordsRefusal(['GET', 'a;b'], [false, true]), null);
  assert.equal(plainWordsRefusal(['-x', 'b'], [true]), null);
  assert.deepEqual(plainWordsRefusal(['-x', 'b'], [false, true]), dash);
  assert.deepEqual(plainWordsRefusal(['-x', 'b'], []), dash);
  assert.equal(plainWordsRefusal(['a;', 'b;c'], [true, false]).short, 'character ";" refused');
  assert.equal(plainWordsRefusal(['-x', 'a"'], []).short, 'character """ refused', 'the characters before the dash');
  assert.equal(plainWordsRefusal(['a"b;'], []).reason, viaTokenizer('a"b;').reason);
  assert.equal(plainWordsRefusal([], []), null);
  assert.deepEqual(splitCommand('GET $x "a\'b" -- ;'), ['GET', '$x', '"a\'b"', '--', ';']);
});

test('ruleSample: the simplest command a word rule allows', () => {
  assert.deepEqual(ruleSample('get pods *'), ['get', 'pods', 'x']);
  assert.deepEqual(ruleSample('  get   * * '), ['get', 'x', 'x']);
  assert.deepEqual(ruleSample('get * *', 'web1'), ['get', 'web1', 'web1']);
  assert.deepEqual(ruleSample('select \\* from orders'), ['select', '*', 'from', 'orders']);
  assert.deepEqual(ruleSample('logs ...'), ['logs']);
  assert.deepEqual(ruleSample('...'), []);
  assert.equal(ruleSample('regex(get .*)'), null);
});

test('fieldWarnings: a word rule whose sample is refused with needs', () => {
  const seen = [];
  const decideSample = (words, rule, index) => {
    seen.push([words, rule, index]);
    if (words[0] === 'delete') return { allowed: false, reason: 'r', short: 's', needs: 'set "readOnly": false on the target' };
    if (words[0] === 'drop') return { allowed: false, reason: 'r', short: 's' };
    return { allowed: true, rule };
  };
  const allow = ['get *', 'regex(delete .*)', 'delete * ...', 'drop x', 'delete \\*'];
  assert.deepEqual(fieldWarnings(allow, decideSample), [
    'allow[2]: this rule never allows anything: set "readOnly": false on the target',
    'allow[4]: this rule never allows anything: set "readOnly": false on the target',
  ]);
  assert.deepEqual(seen, [[['get', 'x'], 'get *', 0], [['delete', 'x'], 'delete * ...', 2], [['drop', 'x'], 'drop x', 3], [['delete', '*'], 'delete \\*', 4]]);
  assert.deepEqual(fieldWarnings('any', decideSample), []);
  assert.deepEqual(fieldWarnings([], decideSample), []);
});

// r -w1 to -wN.
const dashes = (count) => Array.from({ length: count }, (_, k) => `-w${k + 1}`);
// A rule that matches r -w1 to -wN but names no flag: each flag is (?:-wK|[^L]+), and [^L]+ can take it.
const loose = (count, letter) => `regex(r ${dashes(count).map((flag) => `(?:${flag}|[^${letter}]+)`).join(' ')})`;
const spelled = (count) => `regex(r ${dashes(count).join(' ')})`;

test('decide and decideNamed: one count for all the naming of one decision, so time never decides for these rules', () => {
  // K rules that match but name no flag, then the rule that writes every flag. Each of the K rules is too open: its
  // first runs do not fit, so it names nothing and spends nothing, and the last rule names every flag. Past 34 flags
  // the last rule is too long by itself.
  const run = (count, k) => steady(() => baseCommand(
    [...Array.from({ length: k }, (_, j) => loose(count, 'abcdefgh'[j])), spelled(count)],
    `r ${dashes(count).join(' ')}`,
  ));
  const answers = (count) => Array.from({ length: 9 }, (_, k) => run(count, k)).map((decided) => {
    if (decided.allowed) return 'A';
    return decided.short === 'not on allowlist' && decided.reason.endsWith('is too long or too open to name its words on this command, so it named nothing') ? 'L' : decided.short;
  }).join('');
  assert.equal(answers(10), 'AAAAAAAAA');
  assert.equal(answers(30), 'AAAAAAAAA');
  assert.equal(answers(45), 'LLLLLLLLL');
  // The command kind itself lets the flags pass that the last rule writes whole, as on main: allowed.
  assert.equal(steady(() => commandKind.decide({ args: [], allow: [loose(45, 'a'), spelled(45)] }, `r ${dashes(45).join(' ')}`)).allowed, true);
  const refused = run(45, 1);
  assert.equal(refused.unmatched, true);
  assert.ok(refused.reason.endsWith(`The rule ${loose(45, 'a').slice(0, 63)}… is too long or too open to name its words on this command, so it named nothing`), refused.reason);
  // decideNamed: what an earlier rule spent on naming is spent. A rule that names 24 flags, which the check refuses,
  // leaves too little for a second one; the refusal says too long. In the other order the second rule is not needed.
  const args = ['r', ...dashes(24)];
  const first = `regex(zz|r ${dashes(24).join(' ')})`;
  const check = (a, named, rule) => {
    if (rule === first) return { reason: 'not this rule', short: 'first' };
    return named.slice(1).every(Boolean) ? null : { reason: 'a flag is not named', short: 'flag' };
  };
  const decided = steady(() => decideNamed(args, [first, spelled(24)], check));
  assert.equal(decided.short, 'regex rule too long');
  assert.equal(decided.reason, `not this rule. The rule ${spelled(24).slice(0, 63)}… is too long or too open to name its words on this command, so it named nothing`);
  assert.deepEqual(steady(() => decideNamed(args, [spelled(24), first], check)), { allowed: true, rule: spelled(24) });
  assert.deepEqual(steady(() => decideNamed(args, [spelled(24)], check)), { allowed: true, rule: spelled(24) }, 'each decision has a count of its own');
  // Outside a decision each call of matchNamed has a count of its own.
  matchNamed(args, first);
  assert.ok(matchNamed(args, spelled(24)).every(Boolean));
});

test('decide: the refusal names the time guard of the naming when it ran out, and the time limit of a match when that did', () => {
  const rule = 'regex(r -w1 -w2)';
  const [decided] = withLateClock([1000], () => baseCommand([rule], 'r -w1 -w2'));
  assert.equal(decided.short, 'regex rule too slow');
  // The command kind itself lets -w1 and -w2 pass because the pattern writes them whole, as on main.
  assert.equal(withLateClock([1000], () => commandKind.decide({ args: [], allow: [rule] }, 'r -w1 -w2'))[0].allowed, true);
  assert.equal(decided.reason, `not on the allowlist for this target. Allowed: ${rule}. The naming of the words of this decision timed out after 1000 milliseconds, so the rule "${rule}" named nothing`);
  const slow = decide(SLOW_ARGS, [SLOW]);
  assert.equal(slow.reason, `not on the allowlist for this target. Allowed: ${SLOW}. The rule "${SLOW}" timed out after 100 milliseconds on this command, so it was treated as not matching`);
});

test('decideNamed: a rule that matched but was too long to name its words is said so when no rule matched in the end', () => {
  const args = ['r', ...dashes(46), '--json'];
  const rule = `regex(r ${dashes(46).join(' ')}( --json)?)`;
  // The matcher of a kind that gives no way when a flag is not named.
  const match = (a, r, way) => {
    const named = matchNamed(a, r, way);
    return named !== null && named.every(Boolean) ? named : null;
  };
  const decided = steady(() => decideNamed(args, [rule], () => null, match));
  assert.deepEqual(decided, {
    allowed: false,
    reason: `not on the allowlist for this target. Allowed: ${rule}. The rule ${rule.slice(0, 63)}… is too long or too open to name its words on this command, so it named nothing`,
    short: 'not on allowlist',
    unmatched: true,
  });
  assert.deepEqual(steady(() => decideNamed(['r'], ['regex(r -w1)'], () => null, match)), steady(() => decide(['r'], ['regex(r -w1)'])), 'without it, as before');
});

test('the time guard of the naming: once it is used up no naming run is made, and none with a time limit under 1 ms', () => {
  const original = vm.Script.prototype.runInContext;
  const now = performance.now.bind(performance);
  const timeouts = [];
  let late = 0;
  let onCall = () => {};
  vm.Script.prototype.runInContext = function runInContext(context, options) {
    if (context.jobs === null) return original.call(this, context, options);
    timeouts.push(options.timeout);
    onCall(timeouts.length);
    return original.call(this, context, options);
  };
  performance.now = () => now() + late;
  const both = (a, named) => (named[0] && named[1] ? null : { reason: 'not named', short: 'named' });
  try {
    // The first naming run takes 1500 ms, as the clock says: the guard is used up, and no run is made after it.
    onCall = (n) => { if (n === 1) late += 1500; };
    let decided = decideNamed(['get', 'secrets'], ['regex(get secrets|get secrets)', 'regex(get (secrets))'], both);
    assert.equal(decided.short, 'regex rule too slow');
    assert.deepEqual(timeouts, [1000]);
    // The second naming run throws, in the first alternative: no run for the second alternative nor for a later rule.
    timeouts.length = 0;
    late = 0;
    onCall = (n) => { if (n === 2) throw new Error('as if out of time'); };
    decided = decideNamed(['get', 'secrets'], ['regex(get secrets|get secrets)', 'regex(get (secrets))'], both);
    assert.equal(decided.short, 'regex rule too slow');
    assert.equal(timeouts.length, 2);
  } finally {
    vm.Script.prototype.runInContext = original;
    delete performance.now;
  }
});

test('matchNamed: a space with {00} may be missing, and the lazy ? after an optional space is part of it', () => {
  const rows = [
    ['FLUSHDB', 'regex(FLUSHDB {00}.*)', ['F']],
    ['FLUSHDB', 'regex(FLUSHDB {000,1}.*)', ['F']],
    ['a b', 'regex(a ?? b)', ['T T']],
    ['a b', 'regex(a *? b)', ['T T']],
    ['a b', 'regex(a {0,1}? b)', ['T T']],
  ];
  const wrong = rows.filter(([command, rule, expected]) => JSON.stringify(ways(command, rule)) !== JSON.stringify(expected))
    .map(([command, rule, expected]) => `${command} vs ${rule}: ${JSON.stringify(ways(command, rule))}, not ${JSON.stringify(expected)}`);
  assert.deepEqual(wrong, []);
});

test('namedInPattern: true when its count runs out before the alternative that names the word, in either order', () => {
  const word = ';'.repeat(150);
  const before = String.raw`\S` + String.raw`\;`.repeat(200);
  const naming = `echo ${String.raw`\;`.repeat(150)}`;
  assert.equal(`${before}|${naming}`.length, 708);
  for (const source of [`${before}|${naming}`, `${naming}|${before}`]) {
    assert.deepEqual(matchNamed(['echo', word], `regex(${source})`), [true, true], source.slice(0, 20));
    assert.equal(namedInPattern(word, source), true, source.slice(0, 20));
  }
  assert.equal(namedInPattern(word, before), false, 'no place, all scanned');
});

test('namedInPattern: when its count runs out it gives its third parameter, true unless given', () => {
  const word = ';'.repeat(150);
  const before = String.raw`\S` + String.raw`\;`.repeat(200);
  const naming = `echo ${String.raw`\;`.repeat(150)}`;
  const exec = `${'a'.repeat(100000)}|exec web1`;
  assert.equal(namedInPattern('exec', exec), true);
  assert.equal(namedInPattern('exec', exec, true), true);
  assert.equal(namedInPattern('exec', exec, false), false);
  assert.equal(namedInPattern('exec', exec, null), null, 'a lock can tell that the answer is not known');
  // A place found before the count ran out gives true, in the same alternative or an earlier one.
  for (const unsure of [true, false, null]) {
    assert.equal(namedInPattern('ab', `ab ${'xab'.repeat(30000)}`, unsure), true);
    assert.equal(namedInPattern(word, `${before}|${naming}`, unsure), true, 'the count runs out after the place');
  }
  // A place found, or every alternative scanned, does not depend on it.
  for (const unsure of [true, false, null]) {
    assert.equal(namedInPattern(word, `${naming}|${before}`, unsure), true);
    assert.equal(namedInPattern(word, before, unsure), false);
    assert.equal(namedInPattern('exec', 'exec web1', unsure), true);
    assert.equal(namedInPattern('exec', 'get (?=exec)', unsure), false);
  }
});

test('namedInPattern is true for every word that matchNamed names, over generated patterns and commands', () => {
  const next = generator(7);
  const missing = [];
  let checked = 0;
  for (let n = 0; n < 1500; n += 1) {
    const { source, args } = next();
    const rule = `regex(${source})`;
    for (let way = 0, vector = matchNamed(args, rule); vector !== null; way += 1, vector = matchNamed(args, rule, way)) {
      vector.forEach((v, i) => {
        if (!v) return;
        checked += 1;
        if (!namedInPattern(args[i], source)) missing.push(`${args[i]} in ${source}`);
      });
    }
  }
  assert.deepEqual(missing, []);
  assert.ok(checked > 1000, `${checked} named words checked`);
});

// Random patterns with a command that follows one path through each.
function generator(seed) {
  let state = seed >>> 0;
  const random = () => {
    state = (state + 0x6D2B79F5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const pick = (list) => list[Math.floor(random() * list.length)];
  const VOCABULARY = ['a', 'b', '-x', ';', 'a.b', '|', '$(id)', 'ab'];
  const escape = (word) => word.replace(/[\\^$.*+?()[\]{}|]/g, (ch) => `\\${ch}`);
  // Each node: [source, () => sample words].
  const node = (depth) => {
    const kind = depth > 2 ? pick(['word', 'word', 'wild']) : pick(['word', 'word', 'wild', 'seq', 'seq', 'group', 'alt']);
    if (kind === 'word') {
      const word = pick(VOCABULARY);
      return [random() < 0.8 ? escape(word) : word, () => [word]];
    }
    if (kind === 'wild') {
      const [source, sample] = pick([
        ['\\S+', () => [pick(VOCABULARY)]], ['[^ ]+', () => [pick(VOCABULARY)]], ['\\S*', () => [pick(VOCABULARY)]],
        ['.*', () => (random() < 0.5 ? [pick(VOCABULARY)] : [pick(VOCABULARY), pick(VOCABULARY)])], ['[a-z]+', () => ['ab']],
        ['\\w+', () => ['a']],
      ]);
      return [source, sample];
    }
    if (kind === 'seq') {
      const [a, sa] = node(depth + 1);
      const [b, sb] = node(depth + 1);
      const separator = pick([' ', ' ', ' ', ' ?', ' +', ' *', '\\s', ' {0,1}', '[ ]', ' ??']);
      return [`${a}${separator}${b}`, () => [...sa(), ...sb()]];
    }
    if (kind === 'group') {
      const [a, sa] = node(depth + 1);
      const [open, quantifier, times] = pick([
        ['(?: ', '', [1]], ['( ', '?', [0, 1]], ['(?: ', '+', [1, 2]], ['(?: ', '*', [0, 1, 2]], ['(?: ', '{0,2}', [0, 1, 2]],
        ['(?: ', '{00}', [0]], ['(?: ', '{1}', [1]], ['(?: ', '??', [0, 1]],
      ]);
      // A group that starts with its own space follows a word: "w( x)?".
      const [w, sw] = node(depth + 1);
      return [`${w}${open}${a})${quantifier}`, () => {
        const count = pick(times);
        const out = [...sw()];
        for (let n = 0; n < count; n += 1) out.push(...sa());
        return out;
      }];
    }
    const [a, sa] = node(depth + 1);
    const [b, sb] = node(depth + 1);
    return [`(?:${a}|${b})`, () => (random() < 0.5 ? sa() : sb())];
  };
  return () => {
    const tops = Array.from({ length: 1 + Math.floor(random() * 3) }, () => node(0));
    const chosen = pick(tops);
    return { source: tops.map(([source]) => source).join('|'), args: chosen[1]() };
  };
}

test('the time guard of the naming counts only the naming runs, not the checks of the kind nor the matching of a rule', () => {
  const now = performance.now.bind(performance);
  let late = 0;
  performance.now = () => now() + late;
  try {
    // The check of the first rule takes 2000 ms, as the clock says; the second rule is still named.
    const check = (args, named, rule) => {
      if (rule === 'regex(get \\S+)') {
        late += 2000;
        return { reason: 'secrets is not named', short: 'secrets' };
      }
      return named[1] ? null : { reason: 'secrets is not named', short: 'secrets' };
    };
    assert.deepEqual(decideNamed(['get', 'secrets'], ['regex(get \\S+)', 'regex(get secrets)'], check), { allowed: true, rule: 'regex(get secrets)' });
  } finally {
    delete performance.now;
  }
});

// The naming calls made while fn runs: the time limit of each.
function namingCalls(fn) {
  const original = vm.Script.prototype.runInContext;
  const calls = [];
  vm.Script.prototype.runInContext = function runInContext(context, options) {
    if (context.jobs !== null) calls.push(options.timeout);
    return original.call(this, context, options);
  };
  try {
    return [fn(), calls];
  } finally {
    vm.Script.prototype.runInContext = original;
  }
}

test('the bound of the naming: a rule too open for its command names nothing before any run, whatever the machine', () => {
  const xs = Array.from({ length: 28 }, (_, i) => `x${i}`);
  // (a) Ten [^a]+ that can each take a space, and 28 words: too open. The command kind needs -f named: refused.
  const tenOpen = `regex(r${' [^a]+'.repeat(10)} -f)`;
  let [decided, calls] = namingCalls(() => baseCommand([tenOpen], `r ${xs.join(' ')} -f`));
  assert.deepEqual(calls, []);
  assert.deepEqual({ ...decided, argv: undefined }, {
    allowed: false,
    reason: `not on the allowlist for this target. Allowed: ${tenOpen}. The rule ${tenOpen.slice(0, 63)}… is too long or too open to name its words on this command, so it named nothing`,
    short: 'not on allowlist',
    unmatched: true,
    argv: undefined,
  });
  // The command kind itself lets -f pass because the pattern writes it whole, as on main: allowed, with no naming run.
  [decided, calls] = namingCalls(() => commandKind.decide({ args: [], allow: [tenOpen] }, `r ${xs.join(' ')} -f`));
  assert.equal(decided.allowed, true);
  assert.deepEqual(calls, []);
  // (b) Each flag written or \S+: too open; it names nothing and spends nothing, and the rule after it names every flag.
  const allNamed = (a, named) => (named.slice(1).every(Boolean) ? null : { reason: 'a flag is not named', short: 'flag' });
  for (const count of [24, 25]) {
    const open = `regex(r ${dashes(count).map((flag) => `(?:${flag}|\\S+)`).join(' ')})`;
    [decided, calls] = namingCalls(() => decideNamed(['r', ...dashes(count)], [open], allNamed));
    assert.deepEqual(calls, []);
    assert.deepEqual(decided, {
      allowed: false,
      reason: `a flag is not named. The rule ${open.slice(0, 63)}… is too long or too open to name its words on this command, so it named nothing`,
      short: 'regex rule too long',
    });
    assert.deepEqual(steady(() => decideNamed(['r', ...dashes(count)], [open, spelled(count)], allNamed)), { allowed: true, rule: spelled(count) });
  }
  // (c) Before the rule that writes 30 flags, up to eight rules of (?:-wK|[^L]+): each too open, so it is allowed.
  for (const k of [1, 4, 8]) {
    const allow = [...Array.from({ length: k }, (_, j) => loose(30, 'abcdefgh'[j])), spelled(30)];
    assert.equal(steady(() => commandKind.decide({ args: [], allow }, `r ${dashes(30).join(' ')}`)).allowed, true, `K=${k}`);
  }
  [decided, calls] = namingCalls(() => matchNamed(['r', ...dashes(30)], loose(30, 'a')));
  assert.deepEqual([decided.some(Boolean), calls], [false, []]);
});

caseTest('the bound of the naming: the everyday shapes still name their words', () => {
  const rows = [
    ['get secrets -n shop', 'regex(get (pods|secrets) -n \\S+)', ['T T T F']],
    ['ls -l -a -l -a', 'regex(ls( -l| -a)+)', ['T T T T T']],
    ['report --list', 'regex(report .*|report --list)', ['T T']],
    ['DELETE /logs-old', 'regex(DELETE /logs-old|\\S+ \\S+)', ['T T']],
    ['a b c x', 'regex(a .* b .*|a b c x)', ['T T T T']],
    ['get pods -o wide -n shop', 'regex(get pods( -n \\S+| -o wide)+)', ['T T T T T F']],
    ['get web-1', 'regex(get [\\w-]+)', ['T F']],
    ['get secrets -n shop', 'regex(get secrets( -n \\S+)?)', ['T T T F']],
    ['exec web1 -- ls -l', 'regex(exec \\S+ -- .*)', ['T F T F F']],
    ['logs web1 -n shop --tail 100', 'regex(logs \\S+ -n \\S+ --tail \\d+)', ['T F T F T F']],
    ['GET /api/v1/users', 'regex(GET /api/v1/\\S+)', ['T F']],
    ['select a, b from orders where id = 7', 'regex(select .* from orders where id = \\d+)', ['T F F T T T T T F']],
    [words(30).join(' '), `regex(${words(30).join(' ')})`, [words(30).map(() => 'T').join(' ')]],
  ];
  const wrong = rows.filter(([command, rule, expected]) => JSON.stringify(ways(command, rule)) !== JSON.stringify(expected))
    .map(([command, rule, expected]) => `${command} vs ${rule}: ${JSON.stringify(ways(command, rule))}, not ${JSON.stringify(expected)}`);
  assert.deepEqual(wrong, []);
  // Groups of written alternatives that can match at the same place count: thirty (aa|a) on sixty letters do not fit.
  assert.deepEqual(namingCalls(() => matchNamed(['b', 'a'.repeat(60)], `regex(b ${'(?:aa|a)'.repeat(30)})`)), [[false, false], []]);
  assert.deepEqual(matchNamed(['b', 'a'.repeat(6)], `regex(b ${'(?:aa|a)'.repeat(3)})`), [true, false]);
  // So do a letter in either case, a letter as an escape, and repeats that share one word.
  assert.deepEqual(namingCalls(() => matchNamed(['b', 'a'.repeat(30)], `regex(b ${'(?i:a|A)'.repeat(30)})`)), [[false, false], []]);
  assert.deepEqual(namingCalls(() => matchNamed(['b', 'a'.repeat(30)], `regex(b ${'(?:\\x61|a)'.repeat(30)})`)), [[false, false], []]);
  assert.deepEqual(namingCalls(() => matchNamed(['x', 'a'.repeat(28), '-w'], `regex(x ${'[^ ]*'.repeat(12)} -w)`)), [[false, false, false], []]);
  assert.deepEqual(matchNamed(['x', 'a'.repeat(28), '-w'], `regex(x ${'[^ ]*'.repeat(2)} -w)`), [true, false, true]);
});

test('a decision inside a check or a match shares the count and the guard of the decision around it', () => {
  const args = ['r', ...dashes(24)];
  const plain = (a, named) => (named.slice(1).every(Boolean) ? null : { reason: 'a flag is not named', short: 'flag' });
  // The check of the first rule makes a decision of its own that names 24 flags: the second rule then does not fit.
  const inner = `regex(yy|r ${dashes(24).join(' ')})`;
  const check = (a, named, rule) => {
    if (rule === 'regex(r .*)') {
      assert.deepEqual(decideNamed(a, [inner], plain), { allowed: true, rule: inner }, 'the inner decision names its flags');
      return { reason: 'not this rule', short: 'wide' };
    }
    return plain(a, named);
  };
  const decided = steady(() => decideNamed(args, ['regex(r .*)', spelled(24)], check));
  assert.equal(decided.short, 'regex rule too long');
  assert.ok(decided.reason.startsWith(`not this rule. The rule ${spelled(24).slice(0, 63)}`), decided.reason);
  // Without the inner decision the second rule fits: the count was shared, not fresh.
  const light = (a, named, rule) => (rule === 'regex(r .*)' ? { reason: 'not this rule', short: 'wide' } : plain(a, named));
  assert.deepEqual(steady(() => decideNamed(args, ['regex(r .*)', spelled(24)], light)), { allowed: true, rule: spelled(24) });
});

test('runWays: an upper bound by construction; what it does not read does not fit', () => {
  // Anything the reader does not read gives Infinity, which no count holds.
  for (const source of ['(?=a)a', '(?<!a)a', 'a\\1', '\\ba', 'a\\', '[a', '(a', 'a)', '*a', 'a|+', '^*', '[z-a]']) {
    assert.equal(runWays(source, 'a'), Infinity, source);
  }
  // Repeats that share a word multiply, whatever groups wrap them: plain, named, with flags, nested.
  const text = `r ${'a'.repeat(220)}y -f`;
  const bare = runWays('r \\S*\\S*\\S*\\S*y -f', text);
  assert.ok(bare >= 220 ** 4, String(bare));
  for (const wrapped of ['r (?:\\S*)(?:\\S*)(?:\\S*)(?:\\S*)y -f', 'r (\\S*)(?<w>\\S*)(?:(?:\\S*))(?-s:\\S*)y -f']) {
    assert.equal(runWays(wrapped, text), bare, wrapped);
  }
  // A repeat that what must follow it cannot start: only its longest count goes on.
  assert.ok(runWays('r \\S+ -f', text) < 300);
  assert.ok(runWays('r \\S+\\S+ -f', text) > 220 ** 2);
  // A dot is no written character: what it can take is not proven apart from the repeat before it.
  assert.ok(runWays('a*.a*x', `${'a'.repeat(50)}x`) > 50 * 50, 'the counts of the first a* go on past the dot');
  assert.ok(runWays('a*\\.x', `${'a'.repeat(50)}.x`) > runWays('a*\\.x', 'a.x'));
  // A repeat in a repeat: the rounds multiply.
  assert.equal(runWays('(?:a*)*', 'a'.repeat(60)), Infinity);
  assert.equal(runWays('(?:a|aa)+', 'a'.repeat(60)), Infinity);
  assert.ok(runWays('(?:a|b)+', 'ab'.repeat(30)) < 200, 'alternatives with different starts go on one at a time');
  // Closed form: a count of 2147483647 costs no loop, a few steps.
  const work = {};
  assert.equal(runWays('r a{0,2147483647} -f -g', 'r aaa -f -g', work), 5);
  assert.ok(work.steps < 100, String(work.steps));
  assert.equal(runWays('r (?:a|aa){0,2147483647} -f -g', `r ${'a'.repeat(60)} -f -g`, work), Infinity, 'rounds are bounded by the text');
  assert.ok(work.steps < 200, String(work.steps));
  assert.equal(runWays('r (?:ab){2,2147483647} -f', 'r abab -f', work), 2, 'each round takes an a and a b: two rounds, one way');
  assert.ok(work.steps < 100, String(work.steps));
  // With the flag i no written character is proven apart.
  assert.equal(runWays('(?:pods|secrets)', 'pods'), 1);
  assert.equal(runWays('(?i:pods|secrets)', 'pods'), 2);
  assert.equal(runWays('(?:a|aa)', 'aa'), 2);
  // The compiled pieces kept are the last 256: a pattern of 300 classes lets the oldest go, and they compile again.
  const classes = Array.from({ length: 300 }, (_, k) => `[a${k}]`).join('');
  assert.equal(runWays(classes, 'a'), 1);
  assert.equal(runWays('[a0]+', 'a'), 2);
});

test('the bound of the naming: grouped repeats in a word, and a huge count, decide the same on every machine', () => {
  const rule = 'regex(r (?:\\S*)(?:\\S*)(?:\\S*)(?:\\S*)y -f)';
  const [decided, calls] = namingCalls(() => baseCommand([rule], `r ${'a'.repeat(220)}y -f`));
  assert.deepEqual(calls, []);
  assert.equal(decided.short, 'not on allowlist');
  // The command kind itself lets -f pass because the pattern writes it whole, as on main.
  assert.equal(steady(() => commandKind.decide({ args: [], allow: [rule] }, `r ${'a'.repeat(220)}y -f`)).allowed, true);
  assert.ok(decided.reason.endsWith(`The rule ${rule} is too long or too open to name its words on this command, so it named nothing`), decided.reason);
  // A count of 2147483647 is read in one step: the rule names -f and -g and the command is allowed.
  const huge = 'regex(r a{0,2147483647} -f -g)';
  const started = performance.now();
  assert.deepEqual(commandKind.decide({ args: [], allow: [huge] }, 'r aaa -f -g').allowed, true);
  assert.ok(performance.now() - started < 500, `${performance.now() - started} ms`);
  assert.deepEqual(matchNamed(['r', 'aaa', '-f', '-g'], huge), [true, false, true, true]);
});

test('namedInPattern: an alternative longer than its count gives unsure, even with a place at its start', () => {
  const source = `ab ${'xab'.repeat(49000)}`;
  assert.equal(namedInPattern('ab', source, null), null);
  assert.equal(namedInPattern('ab', `ab ${'xab'.repeat(30000)}`, null), true);
});

test('the bound of the naming depends on the text: a short command keeps naming a flag before a repeated group', () => {
  // ( [\](]?\S+)* counts one way a round when the text has no ] or (, and as many rounds as spaces.
  const rules = ['regex(r( --force)( [\\](]?\\S+)*)', 'regex(r( --force)( \\S+)*)', 'regex(r --force( [a-z]?\\S+)*)',
    'regex(r( -f| --force)*( \\S+)*)'];
  const wrong = [];
  for (const rule of rules) {
    for (const n of [2, 3, 5, 10]) {
      const args = ['r', '--force', ...Array.from({ length: n - 2 }, (_, i) => `a${i}`)];
      if (matchNamed(args, rule)?.[1] !== true) wrong.push(`${rule} on ${n} words`);
    }
  }
  assert.deepEqual(wrong, []);
  // A repeat takes at most the longest run of what it matches; a group with a written character at most its count.
  assert.equal(runWays('r(?: [\\](]?\\S+)*', 'r a0 a1'), runWays('r(?: \\S+)*', 'r a0 a1'));
  assert.ok(runWays('r(?: [\\](]?\\S+)*', 'r ]0 ]1') > runWays('r(?: \\S+)*', 'r ]0 ]1'));
  // Alternatives with different written characters: the rounds are as many as all of them, here six.
  assert.equal(runWays('(?:a|b)*', 'ababab'), 14, 'one way, and 6 rounds that each try the other alternative, and 7 counts');
  // A row with two written characters makes at most as many rounds as the rarer of them stands in the text.
  assert.ok(runWays('r(?: a\\S*)*', 'r b b b b b b a') < runWays('r(?: \\S*)*', 'r b b b b b b a'));
});

test('the bound of the naming: its size, RUN_STEPS, is pinned by a rule that just fits and one that just does not', () => {
  const rule = 'regex(select .* from orders where id = \\d+)';
  const command = (n) => ['select', ...Array.from({ length: n }, () => 'a,'), 'from', 'orders', 'where', 'id', '=', '7'];
  // On 165 words select and the words after them are named; on 166 the naming does not fit and names nothing.
  const fits = matchNamed(command(165), rule);
  assert.deepEqual([fits[0], ...fits.slice(-6)], [true, true, true, true, true, true, false]);
  assert.deepEqual(matchNamed(command(166), rule).filter(Boolean), []);
});

test('runWays: its work is about linear in the pattern, with a cap, and a deep pattern does not fit without a throw', () => {
  // The steps runWays made: about five for each character of the pattern, far from the square of it.
  const stepped = (source, text) => {
    const work = {};
    return [runWays(source, text, work), work.steps];
  };
  const flags = `r (?:${Array.from({ length: 3000 }, (_, i) => `-w${i}`).join('|')})`;
  const hosts = `r (?:${Array.from({ length: 3000 }, (_, i) => `web${i}\\.example\\.com`).join('|')})`;
  const letters = `r (?:${Array.from({ length: 5000 }, (_, i) => String.fromCharCode(0x4e00 + i)).join('|')})`;
  for (const [source, text, ways] of [[flags, 'r -w5', 1111], [hosts, 'r web5.example.com', 1], [letters, 'r 一', 1]]) {
    const [found, steps] = stepped(source, text);
    assert.equal(found, ways, source.slice(0, 20));
    assert.ok(steps < 10 * source.length, `${steps} steps for ${source.length} characters`);
  }
  // Groups deeper than 200 levels are not read; a pattern past the cap of steps is not read either.
  for (const depth of [200, 201, 3000, 10000]) {
    const [found, steps] = stepped(`r ${'(?:'.repeat(depth)}-f${')'.repeat(depth)}`, 'r -f');
    assert.equal(found, depth > 200 ? Infinity : 1, String(depth));
    assert.ok(steps < 3000, `${depth}: ${steps} steps`);
  }
  const [long, steps] = stepped('a'.repeat(1100000), 'a');
  assert.deepEqual([long, steps], [Infinity, 400001], 'the reading stops one step past the cap of 400,000');
  // What can be skipped lets what follows it come next: a+ meets the a after b?, so its counts all go on.
  assert.ok(runWays('a+b?a', 'a'.repeat(50)) >= 100, 'without b? skipped, 52');
});

test('the bound of the naming: a deep or a very wide rule decides at once, and names nothing past the cap', () => {
  for (const depth of [3000, 10000]) {
    const rule = `regex(r ${'(?:'.repeat(depth)}-f${')'.repeat(depth)})`;
    const decided = steady(() => baseCommand([rule], 'r -f'));
    assert.equal(decided.short, 'not on allowlist');
    assert.ok(decided.reason.endsWith('is too long or too open to name its words on this command, so it named nothing'));
    // The command kind itself lets -f pass because the pattern writes it whole, as on main: allowed.
    assert.equal(steady(() => commandKind.decide({ args: [], allow: [rule] }, 'r -f')).allowed, true);
  }
  const list = (n) => `regex(r (?:${Array.from({ length: n }, (_, i) => `-w${i}`).join('|')}))`;
  const started = performance.now();
  assert.equal(baseCommand([list(3000)], 'r -w5').short, 'not on allowlist');
  assert.ok(performance.now() - started < 1000, `${performance.now() - started} ms`);
  // The command kind itself lets -w5 pass because the pattern writes it whole, as on main: allowed.
  assert.equal(steady(() => commandKind.decide({ args: [], allow: [list(3000)] }, 'r -w5')).allowed, true);
  assert.deepEqual(matchNamed(['r', '-w5'], list(800)), [true, true]);
});

test('namedInPattern: a source of many alternatives is read once for all the words asked of it', () => {
  // More alternatives than the 256 patterns kept: the words of one source read it once, whatever their number.
  for (const n of [300, 600]) {
    const source = Array.from({ length: n }, (_, i) => (i % 2 ? `x \\;${i}` : `\\S\\;${i}`)).join('|');
    const before = namingReadings();
    const answers = Array.from({ length: n }, (_, i) => namedInPattern(`;${i}`, source, null));
    assert.equal(namingReadings() - before, 1, String(n));
    assert.deepEqual(answers, answers.map((_, i) => i % 2 === 1), String(n));
  }
  // Past 256 sources kept, the oldest is let go: asked again, it is read again, and gives the same answers.
  const before = namingReadings();
  const answers = Array.from({ length: 257 }, (_, k) => namedInPattern(`r${k}`, `q|r${k}`));
  assert.deepEqual([answers.every(Boolean), namedInPattern('r0', 'q|r0'), namedInPattern('s', 'q|r0')], [true, true, false]);
  assert.equal(namingReadings() - before, 258, '257 sources, and the first again');
});

test('the bound of the naming reads the text and the pattern in the same units, those of the regex without u', () => {
  // A character outside the first plane is two units: four repeats of it share a word of 240 of them.
  const emoji = '\u{1F600}';
  const word = `${emoji.repeat(240)}y`;
  for (const piece of [`(?:${emoji})*`, `[${emoji}]*`, `(?:[${emoji}])*`]) {
    assert.ok(runWays(`r ${piece.repeat(4)}y -f`, `r ${word} -f`) > 240 ** 3, piece);
  }
  const rule = `regex(r ${`(?:${emoji})*`.repeat(4)}y -f)`;
  const needsF = (a, named) => (named[2] ? null : { reason: '-f is not named', short: '-f' });
  const [decided, calls] = namingCalls(() => decideNamed(['r', word, '-f'], [rule], needsF));
  assert.deepEqual(calls, []);
  assert.deepEqual(decided, {
    allowed: false,
    reason: `-f is not named. The rule ${rule} is too long or too open to name its words on this command, so it named nothing`,
    short: 'regex rule too long',
  });
  // A written beginning that ends on half of the character starts one that holds the whole of it.
  assert.equal(runWays(`(?:\uD83D|${emoji}x)`, `${emoji}x`), 2);
  // A written character with ? is not one a round must take: (?:a?b)+ makes as many rounds as the b of the text.
  assert.equal(runWays('(?:a?b)+', 'bbbbbb'), runWays('(?:b)+', 'bbbbbb') + 6);
});

test('a word that holds a character outside the Basic Multilingual Plane is named as any other word', () => {
  // The pattern is read by UTF-16 unit, so the word is too: such a character is two units, a pair of surrogates.
  const emoji = '\u{1F600}';
  assert.deepEqual(matchNamed(['say', emoji], `regex(say ${emoji})`), [true, true]);
  assert.deepEqual(matchNamed(['say', `a${emoji}b`], `regex(say a${emoji}b)`), [true, true]);
  assert.deepEqual(matchNamed(['say', emoji], `regex(say (${emoji}|x))`), [true, true]);
  assert.equal(namedInPattern(emoji, `say ${emoji}`), true);
  assert.equal(writtenInPattern(emoji, `say ${emoji}`), true);
  // Not named where only a wildcard took it, or where it touches an open part, as for every other word.
  assert.deepEqual(matchNamed(['say', emoji], 'regex(say \\S+)'), [true, false]);
  assert.deepEqual(matchNamed(['say', `${emoji}x`], `regex(say ${emoji}.*)`), [true, false]);
  assert.equal(namedInPattern(emoji, `say ${emoji}.*`), false);
  // A character of the plane is named as before.
  assert.deepEqual(matchNamed(['say', 'é'], 'regex(say é)'), [true, true]);
});
