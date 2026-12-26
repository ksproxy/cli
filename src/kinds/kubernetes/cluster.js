import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import path from 'node:path';
import { spawn } from 'node:child_process';
import {
  dropDataVolume, ensureDir, kubectlBin, MAC_STARTS, rootStateDir, socketDir as socketDirOf, socketPath, writeFileAtomic,
} from '../../inventory/paths.js';
import { clip } from '../../cli/text.js';
import {
  decideNamed, isRegexRule, namedInPattern, regexSource, ruleSample, withAt,
} from '../../rules/allowlist.js';
import { blockWarnings } from '../../rules/block.js';
import {
  commandLine, isProxyCommand, pidGone, processStartTime,
} from '../../server/session.js';
import { noted } from '../../start/started.js';
import { closeMaster, openMaster } from '../ssh/master.js';
import { savedPasswordLogin } from '../ssh/password-login.js';
import { limitsChecker } from '../../secrets/secret-file.js';
import { fileRootsRefusal } from '../engines/file-roots.js';

// The verbs that work on no resource, so that a secret word after them reads no secret.
const NO_RESOURCE_VERBS = new Set([
  'explain', 'version', 'api-resources', 'api-versions', 'auth', 'cluster-info', 'completion', 'options', 'plugin',
  'kustomize', 'proxy', 'config',
]);
// The verbs whose words name a pod, a container, a node or a local path, never a resource type that kubectl reads
// through the API: a word secrets after them is a name, and reads no Secret.
const POD_VERBS = new Set(['exec', 'attach', 'port-forward', 'cp', 'run', 'debug', 'logs', 'top']);
// Whether the first token of a reading is a verb that reads a resource type: *, or small letters and "-" that are not
// a verb of NO_RESOURCE_VERBS or POD_VERBS.
const resourceVerb = (verb) => verb === '*' || (/^[a-z-]+$/.test(verb) && !NO_RESOURCE_VERBS.has(verb) && !POD_VERBS.has(verb));

// A word where kubectl reads a resource that opens the secrets path: a part of it (split on ",") that is secret or
// secrets, alone or before "." or "/". The gate refuses on a wider test (secretWord, which also reads after "=").
const openSecret = (word) => word.split(',').some((part) => SECRET.test(part));

// The paths that kubectl proxy rejects. Each opens for a rule whose reading (ruleReadings) starts with one of its verbs,
// or passes its test: a secret word where a resource stands, after a verb that works on resources; or create with the
// resource word token. writes(words) gives the warning of a rule that names the guarded thing but opens nothing;
// holds(places) that of a regex rule that holds it where no command can get it named.
const REJECTS = [
  { path: '^/api/.*/pods/.*/exec', name: 'exec', verbs: ['exec', 'cp'] },
  { path: '^/api/.*/pods/.*/attach', name: 'attach', verbs: ['attach', 'run', 'debug'] },
  { path: '^/api/.*/pods/.*/portforward', name: 'port-forward', verbs: ['port-forward'] },
  {
    path: '^/api/.*/secrets',
    name: 'secrets',
    test: (tokens) => resourceVerb(tokens[0]) && resourceWords(tokens).some(openSecret),
    writes: (words) => {
      const word = words.find(mentionsSecret);
      return word === undefined ? null
        : `this rule names "${word}", but not as a resource that a verb reads, so the proxy keeps secrets closed; if a command of this rule should read secrets, write the verb and the resource first, alone between plain spaces (for example get secrets)`;
    },
    // Only after a verb that may read a resource type: none of the verb piece, or one that resourceVerb accepts.
    holds: (verbRuns, resourceRuns, unnamed) => {
      if (verbRuns.length > 0 && !verbRuns.some(resourceVerb)) return null;
      const word = resourceRuns.find((run) => /^secrets?$/i.test(run) && unnamed(run));
      return word === undefined ? null : HELD(word, 'secrets');
    },
  },
  {
    path: '^/api/.*/serviceaccounts/.*/token',
    name: 'tokens',
    test: (tokens) => tokens[0] === 'create' && resourceWords(tokens)[0] === 'token',
    writes: (words) => (words.includes('create') && words.includes('token')
      ? 'this rule names "create" and "token", but not as create token, so the proxy keeps tokens closed; if a command of this rule should make a token, write create token first, alone between plain spaces'
      : null),
    // When both are named, writes has warned already, so one of them is unnamed here.
    holds: (verbRuns, resourceRuns, unnamed) => {
      if (!verbRuns.includes('create') || resourceRuns[0] !== 'token') return null;
      const word = ['token', 'create'].find(unnamed);
      return word === undefined ? null : HELD(word, 'tokens');
    },
  },
];
for (const entry of REJECTS.filter((e) => e.verbs !== undefined)) {
  entry.writes = (words) => {
    const verb = entry.verbs.find((word) => words.includes(word));
    return verb === undefined ? null
      : `this rule names "${verb}", but not as its verb, so the proxy keeps ${entry.name} closed; if "${verb}" is meant as the command, write it first, alone between plain spaces`;
  };
  entry.holds = (verbRuns, resourceRuns, unnamed) => {
    const verb = entry.verbs.find((word) => verbRuns.includes(word) && unnamed(word));
    return verb === undefined ? null : HELD(verb, entry.name);
  };
}

export const REJECT_PATHS = REJECTS.map((entry) => entry.path).join(',');

export function kubeconfigText(targets) {
  const clusters = targets.map((t) => [
    `- name: ${t.name}`,
    '  cluster:',
    `    server: http://127.0.0.1:${t.proxyPort}`,
  ].join('\n'));
  const contexts = targets.map((t) => [
    `- name: ${t.name}`,
    '  context:',
    `    cluster: ${t.name}`,
    '    user: none',
  ].join('\n'));
  return [
    'apiVersion: v1',
    'kind: Config',
    'clusters:',
    ...clusters,
    'users:',
    '- name: none',
    '  user: {}',
    'contexts:',
    ...contexts,
    '',
  ].join('\n');
}

export function proxyArgs(kubeconfig, port, reject = REJECT_PATHS) {
  return ['--kubeconfig', kubeconfig, 'proxy', '--address=127.0.0.1', `--port=${port}`, `--reject-paths=${reject}`];
}

// The flags of FLAGS that take no value, so that the word after them is not their value. Any other flag word without
// "=" is read as taking the next word, so that a value never counts as a resource.
const NO_VALUE_FLAGS = new Set([
  '-A', '--all-namespaces', '--all', '-w', '--watch', '--watch-only', '--show-labels', '--show-kind', '--no-headers',
  '--ignore-not-found', '--show-managed-fields', '--output-watch-events', '--show-events', '-R', '--recursive', '--follow',
  '--timestamps', '--previous', '--all-containers', '--prefix', '--ignore-errors', '--all-pods', '--server-side',
  '--force-conflicts', '--overwrite', '--force', '--now', '--save-config', '--list', '--delete-emptydir-data',
  '--ignore-daemonsets', '--disable-eviction', '--namespaced', '--cached', '--client', '--quiet', '-q', '--sum',
]);
// A piece of a pattern that is plain text: letters, digits, "-", "_", "/", ",", "=", ":", "@", and a "\" before a
// character that is not a letter or a digit, which is that character (the pattern has no flag).
const PLAIN_PIECE = /^(?:[A-Za-z0-9_\-/,=:@]|\\[^A-Za-z0-9])+$/;
// A pattern with a lookaround, \b, \B, a backreference or a group with the flag m has no reading and holds no word: the
// naming names nothing in it.
const NO_READING = /\(\?<?[=!]|\\[bB1-9]|\\k<|\(\?[a-z]*m[a-z]*(?:-[a-z]*)?:/;
const MAX_READINGS = 256;
// The most sample commands of one reading that the gate tries.
const MAX_SAMPLES = 16;
// A quantifier at the start of a text, with its lazy "?".
const QUANTIFIER = /^(?:[*+?]|\{\d*(?:,\d*)?\})\??/;
// A quantifier that allows zero times, as the naming reads it: ?, *, {0}, {00,}, {0,n}.
const ZERO_TIMES = /^(?:[?*]|\{0+(?:,\d*)?\})/;
// What follows the "(" of a group whose words count as the words of the group: "?:", a name, or flags ("?i:", "?-i:").
const GROUP_PREFIX = /^\?(?:<[A-Za-z_$][\w$]*>|[a-z]*(?:-[a-z]*)?:)/;

// The words of a reading of a rule that stand where kubectl reads a resource: the first word after the verb that is
// neither a flag nor the value of one, when it is written out, and every written word of the form TYPE/NAME. A word
// after "--" is never a flag; "..." ends the reading; * is a word that is not written, and \* the word *.
function resourceWords(tokens) {
  const words = [];
  let ended = false;
  for (let i = 1; i < tokens.length && tokens[i] !== '...'; i += 1) {
    const token = tokens[i];
    if (!ended && token === '--') {
      ended = true;
    } else if (!ended && token.startsWith('-') && token !== '-') {
      const name = flagName(token);
      if (!token.includes('=') && !NO_VALUE_FLAGS.has(name) && !(name === '-f' && tokens[0] === 'logs')) i += 1;
    } else {
      words.push(token);
    }
  }
  const literal = (word) => word !== '*';
  const plain = (word) => (word === '\\*' ? '*' : word);
  const first = words.length > 0 && literal(words[0]) ? [plain(words[0])] : [];
  return [...first, ...words.slice(1).filter((word) => literal(word) && word.includes('/')).map(plain)];
}

// Splits a pattern at each sep that stands outside a group, a class and an escape.
function splitTop(source, sep) {
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < source.length; i += 1) {
    const ch = source[i];
    if (ch === '\\') {
      i += 1;
    } else if (ch === '[') {
      i += 1;
      while (i < source.length && source[i] !== ']') i += source[i] === '\\' ? 2 : 1;
    } else if (ch === '(') {
      depth += 1;
    } else if (ch === ')') {
      depth -= 1;
    } else if (ch === sep && depth === 0) {
      parts.push(source.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(source.slice(start));
  return parts;
}

// The words of a plain piece, without its escapes.
const unescaped = (piece) => piece.replace(/\\(.)/g, '$1');

// The end of the group that opens at index i of a source: the index after its ")", passing escapes and classes (past
// the end for a group that is not closed, which a valid pattern does not have).
function groupEnd(source, i) {
  let depth = 0;
  let j = i;
  for (; j < source.length; j += 1) {
    if (source[j] === '\\') {
      j += 1;
    } else if (source[j] === '[') {
      j += 1;
      while (j < source.length && source[j] !== ']') j += source[j] === '\\' ? 2 : 1;
    } else if (source[j] === '(') {
      depth += 1;
    } else if (source[j] === ')') {
      depth -= 1;
      if (depth === 0) break;
    }
  }
  return j + 1;
}

// One alternative of a pattern as a list of items, from its start, without a "^" at its start and a "$" at its end:
// { sep: 'space' } for one plain space; { sep: 'loose' } for a space with a quantifier that keeps at least one; { sep:
// 'weak' } for a space that may be missing or a \s, after which the naming does not count the word before as standing
// alone; { optional: true } for a group that may match nothing (?, *, {0...}), which the naming looks past; and { text,
// words } for each piece between them: words are what a plain piece, or a group of plain alternatives that fills the
// piece, stands for, else null.
function alternativeItems(alternative) {
  let source = alternative.startsWith('^') ? alternative.slice(1) : alternative;
  if (source.endsWith('$')) source = source.slice(0, -1);
  const items = [];
  let text = '';
  let group = null;
  const flush = () => {
    if (text !== '') items.push({ text, words: group ?? (PLAIN_PIECE.test(text) ? [unescaped(text)] : null) });
    text = '';
    group = null;
  };
  for (let i = 0; i < source.length;) {
    if (source[i] === ' ' || source.startsWith('\\s', i)) {
      const width = source[i] === ' ' ? 1 : 2;
      const quantifier = QUANTIFIER.exec(source.slice(i + width))?.[0] ?? '';
      flush();
      let sep = 'loose';
      if (width === 1 && quantifier === '') sep = 'space';
      else if (width === 2 || ZERO_TIMES.test(quantifier)) sep = 'weak';
      items.push({ sep });
      i += width + quantifier.length;
    } else if (source[i] === '(') {
      const end = groupEnd(source, i);
      const quantifier = QUANTIFIER.exec(source.slice(end))?.[0] ?? '';
      const inner = source.slice(i + 1, end - 1).replace(GROUP_PREFIX, '');
      if (ZERO_TIMES.test(quantifier)) {
        flush();
        items.push({ optional: true });
      } else {
        const alternatives = splitTop(inner, '|');
        const plain = quantifier === '' && text === '' && alternatives.every((word) => PLAIN_PIECE.test(word));
        text += source.slice(i, end + quantifier.length);
        group = plain ? alternatives.map(unescaped) : null;
        if (!plain) group = null;
      }
      i = end + quantifier.length;
    } else {
      const width = source[i] === '\\' ? 2 : 1;
      if (source[i] === '[') {
        const close = groupEnd(`(${source.slice(i)})`, 0) - 2;
        text += source.slice(i, i + close);
        i += close;
      } else {
        text += source.slice(i, i + width);
        i += width;
      }
      group = null;
    }
  }
  flush();
  return items;
}

// The pieces of an alternative of the pattern source that are read as places: from the start, each piece with words
// while one plain space stands before it (an optional group between them is passed over, but one at the start that a
// space follows ends the places, since the first word of a match is then the group or the space), each word kept only
// when the naming can name it in this alternative and in the whole pattern (namedInPattern). When namedInPattern ran
// out of its count, the answer is not known (null), and the word is not kept: the lock never opens a path on a guess.
// A space at the very start ends the places too: the
// first word of a match then starts with it. A place before a weak
// space (with only optional groups between them) is dropped: the naming does not name its word there. A * of the
// pattern (\*) is the word *, written \* as a word rule writes it.
function leadingPlaces(alternative, source) {
  const named = (word) => [alternative, source].every((pattern) => namedInPattern(word, pattern, null) === true);
  const places = [];
  let sep = 'start';
  let placed = false;
  for (const item of alternativeItems(alternative)) {
    if (item.optional) {
      if (sep === 'start') sep = 'optional';
      continue;
    }
    if (item.sep !== undefined) {
      if (item.sep === 'weak' && placed) places.pop();
      if (sep === 'start' || sep === 'loose' || sep === 'optional' || item.sep === 'weak' || (item.sep === 'space' && sep === 'space')) break;
      sep = item.sep;
      placed = false;
      continue;
    }
    if (sep !== 'start' && sep !== 'optional' && sep !== 'space') break;
    const words = (item.words ?? []).filter(named)
      .map((word) => (word === '*' ? '\\*' : word));
    if (words.length === 0) break;
    places.push(words);
    sep = 'none';
    placed = true;
  }
  return places;
}

// The readings of a rule, each a list of tokens as a word rule writes them: a word rule is one; a regex rule gives,
// for each top-level alternative, every way to read its leading places (up to MAX_READINGS, and none for a pattern
// with a lookaround, \b, \B or a backreference), each with its alternative (null for a word rule).
function ruleReadings(rule) {
  if (!isRegexRule(rule)) return [{ tokens: rule.trim().split(/\s+/), alternative: null }];
  const source = regexSource(rule);
  if (NO_READING.test(source)) return [];
  return splitTop(source, '|').flatMap((alternative) => {
    let readings = [[]];
    for (const words of leadingPlaces(alternative, source)) {
      if (readings.length * words.length > MAX_READINGS) break;
      readings = readings.flatMap((reading) => words.map((word) => [...reading, word]));
    }
    return readings.filter((reading) => reading.length > 0).map((tokens) => ({ tokens, alternative }));
  });
}

// The sample commands of a reading, for the gate to try, each { args, open, ends }: open, the indexes of its words
// that a part of the rule does not write (a * of a word rule; a word of a regex rule with a character that a class or
// a wildcard stands for, or a part with an open count); ends, the places where the rule lets more words stand (... of
// a word rule, an open count that a sample leaves out). Null when there are more than MAX_SAMPLES or the pattern has a
// part that patternSamples does not write. A word rule gives ruleSample: its literals, \* as *, each * as x, ... left
// out. A regex reading gives the samples of its alternative (patternSamples), split on spaces: every way through its
// groups, also those that do not open the path, which can only keep it open (refusedForSure must hold for each).
function readingSamples(rule, reading) {
  if (reading.alternative === null) {
    const tokens = reading.tokens;
    const kept = tokens.filter((token) => token !== '...');
    return [{
      args: ruleSample(rule),
      open: kept.flatMap((token, k) => (token === '*' ? [k] : [])),
      ends: tokens.flatMap((token, k) => (token === '...' ? [tokens.slice(0, k).filter((t) => t !== '...').length] : [])),
    }];
  }
  const texts = patternSamples(reading.alternative);
  if (texts === null) return null;
  return texts.map((text) => {
    const sample = { args: [], open: [], ends: [] };
    for (const word of text.split(' ')) {
      const plain = word.replaceAll(OPEN_MARK, '');
      if (plain === '' && word !== '') {
        sample.ends.push(sample.args.length);
        continue;
      }
      if (word !== plain) sample.open.push(sample.args.length);
      sample.args.push(plain);
    }
    return sample;
  });
}

// The words that stand for a word of a sample that a part of the rule does not write, or that are put where the rule
// lets more words stand, to find whether the refusal of the gate falls on that word (refusedForSure).
const TRIED_WORDS = ['x', 'web1', '-A', '-w', '-n', '-i', '-o', 'json', '8080', 'web1:/a', '/tmp/a', 'a=b', '--'];

// The characters a class or a wildcard of a sample stands for, in this order: letters first, so that a sample does
// not make a flag where the pattern does not write one.
const SAMPLE_CHARS = [...new Set([...'xqzabcdefghijklmnoprstuvwy0123456789', ...Array.from({ length: 95 }, (_, i) => String.fromCharCode(32 + i))])];

// The least and the most times of a count after a part of a pattern ('' is once), or null for a count that the
// pattern reads as text ({,n}) or of more than 1000 times.
function countRange(count) {
  const plain = count.replace(/(.)\?$/, '$1');
  if (plain === '') return [1, 1];
  if (plain === '?') return [0, 1];
  if (plain === '*') return [0, Infinity];
  if (plain === '+') return [1, Infinity];
  const braces = /^\{(\d+)(,(\d*))?\}$/.exec(plain);
  if (braces === null || Number(braces[1]) > 1000) return null;
  const least = Number(braces[1]);
  if (braces[2] === undefined) return [least, least];
  return [least, braces[3] === '' ? Infinity : Number(braces[3])];
}

// The mark of a character or a part of a sample that the pattern does not write (patternSamples).
const OPEN_MARK = '\u0001';

// The texts that a part of a pattern matches when every count is at its least and every class or wildcard is one
// character (the first of SAMPLE_CHARS that it takes), one text for each way through its groups, or null for more than
// MAX_SAMPLES texts or a part it does not write (an escape other than of a sign, \s, \S, \w, \W, \d, \D, \xHH and
// \uHHHH; a lookaround, \b and a backreference have no reading, NO_READING). OPEN_MARK goes before a character that a
// part stands for when it takes more than one (a wildcard, a class of more than one character), and before a part with
// a count that allows two or more more times, which is written its least times.
function patternSamples(source) {
  let i = 0;
  const one = (test) => {
    const chars = SAMPLE_CHARS.filter((c) => test(c));
    if (chars.length === 0) return null;
    return [chars.length === 1 && !test('\t') && !test('é') ? chars[0] : OPEN_MARK + chars[0]];
  };
  const atom = () => {
    const c = source[i];
    if (c === '(') {
      const prefix = /^\((?:\?(?:<[A-Za-z_$][\w$]*>|[a-z]*(?:-[a-z]*)?:))?/.exec(source.slice(i))[0];
      i += prefix.length;
      const texts = alternatives();
      i += 1;
      return texts;
    }
    if (c === '[') {
      let end = i + 1;
      while (source[end] !== ']') end += source[end] === '\\' ? 2 : 1;
      const set = new RegExp(source.slice(i, end + 1));
      i = end + 1;
      return one((ch) => set.test(ch));
    }
    i += 1;
    if (c === '.') return one((ch) => ch !== '\n');
    if (c === '^' || c === '$') return [''];
    if (c !== '\\') return [c];
    const escape = /^(?:x[0-9A-Fa-f]{2}|u[0-9A-Fa-f]{4}|[sSwWdD]|[^A-Za-z0-9])/.exec(source.slice(i));
    if (escape === null) return null;
    i += escape[0].length;
    const set = new RegExp(`\\${escape[0]}`);
    return one((ch) => set.test(ch));
  };
  const sequence = () => {
    let texts = [''];
    while (i < source.length && source[i] !== '|' && source[i] !== ')') {
      const part = atom();
      if (part === null) return null;
      const space = part.length === 1 && part[0] === ' ';
      const count = QUANTIFIER.exec(source.slice(i))?.[0] ?? '';
      i += count.length;
      const range = countRange(count);
      if (range === null) return null;
      const [least, most] = range;
      // A command has one space between its words, never two: a space with a count stands for one space, or none.
      const last = space ? Math.min(Math.max(least, 1), most) : most;
      const counts = last - least > 1 ? [least] : [...new Set([least, last])];
      const repeated = counts.flatMap((n) => {
        let made = [''];
        for (let k = 0; k < n; k += 1) made = made.flatMap((text) => part.map((p) => text + p)).slice(0, MAX_SAMPLES + 1);
        return last - least > 1 ? made.map((text) => OPEN_MARK + text) : made;
      });
      texts = texts.flatMap((text) => repeated.map((p) => text + p));
      if (texts.length > MAX_SAMPLES) return null;
    }
    return texts;
  };
  const alternatives = () => {
    const texts = [];
    for (;;) {
      const part = sequence();
      if (part === null) return null;
      texts.push(...part);
      if (texts.length > MAX_SAMPLES) return null;
      if (source[i] !== '|') return texts;
      i += 1;
    }
  };
  return alternatives();
}

// Whether the gate refuses a sample under the rule for sure, so that no command of its way through the rule passes. A
// sample with no open word and no end (written whole) is refused for sure when the gate refuses it for any reason but
// a field of the target (needs: manifestRoots or fileRoots, which the lock does not look at). Else every refusal must be
// one that no rule lifts (never), and it must not fall on a word that the rule does not write: the gate must refuse so
// with each word of TRIED_WORDS in the place of each open word, and put at each end.
// A refusal of a decision whose naming ran out of its count or time (too long, too open or too slow) proves nothing.
function refusedForSure(rule, sample) {
  const whole = sample.open.length === 0 && sample.ends.length === 0;
  const refused = (args) => {
    let sure = true;
    let matched = false;
    const check = (words, named, tried) => {
      const refusal = hardRefusalDetail(words, [], { named, rule: tried });
      if (tried !== null) matched = true;
      if (tried !== null && refusal !== null && refusal.never !== true && (!whole || refusal.needs !== undefined)) sure = false;
      return refusal;
    };
    const decision = decideNamed(args, [rule], check);
    if (decision.allowed || /too long|too open|too slow/.test(decision.reason)) return false;
    // A word that a * of a word rule cannot be (a flag) is passed over; for a regex rule, a sample or a tried word
    // that the pattern does not match proves nothing, as the commands of that way are not known.
    return sure && (matched || !isRegexRule(rule));
  };
  if (!refused(sample.args)) return false;
  return sample.open.every((k) => TRIED_WORDS.every((word) => refused(sample.args.with(k, word))))
    && sample.ends.every((k) => TRIED_WORDS.every((word) => refused(sample.args.toSpliced(k, 0, word))));
}

// How a rule stands to a path of REJECTS: 'open' when a reading opens it (starts with a verb of the path, or passes its
// test) and the gate may allow a command of that reading; 'refused' when readings open it but the gate refuses a
// sample of each for sure (refusedForSure), so that no command of the path passes; else 'closed'.
function pathState(entry, rule) {
  const opens = (tokens) => (entry.verbs === undefined ? entry.test(tokens) : entry.verbs.includes(tokens[0]));
  const opening = ruleReadings(rule).filter(({ tokens }) => opens(tokens));
  if (opening.length === 0) return 'closed';
  const open = opening.some((reading) => {
    const samples = readingSamples(rule, reading);
    return samples === null || !samples.every((sample) => refusedForSure(rule, sample));
  });
  return open ? 'open' : 'refused';
}

// The indexes of the allow rules that a block rule makes dead (blockWarnings says which, in the form allow[N]: ...).
function deadRules(allow, block) {
  return new Set(blockWarnings(allow, block).flatMap((warning) => {
    const found = /^allow\[(\d+)\]/.exec(warning);
    return found === null ? [] : [Number(found[1])];
  }));
}

// The rules of an allow list that are texts and not dead, as texts; none for "any" or another value.
function ruleList(allow, block) {
  if (!Array.isArray(allow)) return [];
  const dead = deadRules(allow, block);
  return allow.filter((rule, i) => typeof rule === 'string' && !dead.has(i));
}

// The --reject-paths value of the kubectl proxy of a target: the paths of REJECT_PATHS that no rule of its allow opens,
// or ^$ (no path) when the rules open all five. "any" opens none. A rule that a block rule makes dead opens none: no
// command of it can run. A block rule that covers only some commands of a rule changes nothing here: the proxy cannot
// tell the commands apart.
export function rejectPaths(allow, block) {
  const rules = ruleList(allow, block);
  const kept = REJECTS.filter((entry) => !rules.some((rule) => pathState(entry, rule) === 'open')).map((entry) => entry.path);
  return kept.length === 0 ? '^$' : kept.join(',');
}

// Whether a word holds a secret: the secret test of the gate, or a part between "/" that is secret or secrets (a path
// of --raw).
function mentionsSecret(word) {
  return secretWord(word) || word.split('/').some((part) => /^secrets?$/i.test(part));
}

// The words that a rule names: the tokens of a word rule but * and ... (\* is the word *); for a regex rule, each
// piece of the pattern between spaces, "(", ")", "|", "^" and "$" that are not escaped, without its escapes, that the
// naming can name (namedInPattern). With answer null: the pieces of a regex rule for which namedInPattern ran out of
// its count, so that it is not known whether the naming can name them; none for a word rule.
function namedWords(rule, answer = true) {
  if (!isRegexRule(rule)) {
    if (answer === null) return [];
    return commandPart(rule.trim().split(/\s+/)).filter((token) => token !== '*' && token !== '...').map((token) => (token === '\\*' ? '*' : token));
  }
  const source = regexSource(rule);
  // Each top-level alternative apart: the container command of one ends no other.
  const pieces = splitTop(source, '|').flatMap((alternative) => commandPart(alternative.split(/(?<!\\)[\s()|^$]+/)
    .filter((piece) => piece !== '').map((piece) => piece.replace(GROUP_PREFIX, '').replace(/\\([^A-Za-z0-9])/g, '$1'))));
  return [...new Set(pieces)].filter((word) => namedInPattern(word, source, null) === answer);
}

// The mark of a part of a piece that is not plain text.
const OPEN_PART = '\u0000';

// A piece of a pattern as the text it matches, with OPEN_PART for each part that is not plain text: a class, the
// opening of a group, ")", "|", ".", a quantifier, "^", "$", and an escape of a letter or a digit (\s, \S, \w, \d,
// \cX ...) but \xHH and \uHHHH, which are the character they write; "\" before another character is that character.
function pieceText(text) {
  const part = /\[(?:\\.|[^\]\\])*\]|\((?:\?(?:<[A-Za-z_$][\w$]*>|<?[=!]|[a-z]*(?:-[a-z]*)?:))?|\\x([0-9A-Fa-f]{2})|\\u([0-9A-Fa-f]{4})|\\c[A-Za-z]|\\([^A-Za-z0-9])|\\.|[.)|*+?{}^$]/g;
  return text.replace(part, (whole, hex, code, char) => {
    if (char !== undefined) return char;
    return hex === undefined && code === undefined ? OPEN_PART : String.fromCharCode(parseInt(hex ?? code, 16));
  });
}

// The words that a piece of a pattern holds standing apart, for the "holds" warning: the runs of letters, digits and
// "-" of pieceText with an open part, a white space, or the start or the end of the piece on each side. Where kubectl
// reads a resource (resource true), a "," before a run, and a ",", "." or "/" after it, also set it apart, since
// kubectl reads the run there as a resource of its own.
function pieceRuns(text, resource = false) {
  const plain = pieceText(text);
  const apart = (ch, separators) => ch === undefined || ch === OPEN_PART || /\s/.test(ch) || (resource && separators.includes(ch));
  return [...plain.matchAll(/[A-Za-z0-9-]+/g)]
    .filter((run) => apart(plain[run.index - 1], ',') && apart(plain[run.index + run[0].length], ',./'))
    .map((run) => run[0]);
}

// An alternative with each space written another way (\x20, \u0020, [ ] or "\ ") made \s, a separator that
// alternativeItems reads, for the "holds" warning; a class and any other escape are kept as they are.
function spacesAsSeparators(alternative) {
  return alternative.replace(/\[(?:\\.|[^\]\\])*\]|\\(?:x20|u0020|.)/g, (part) => (['[ ]', '\\x20', '\\u0020', '\\ '].includes(part) ? '\\s' : part));
}

// The places of the "holds" warning, for each alternative of a regex rule: the runs of its first piece (the verb) and
// of its pieces where kubectl reads a resource (resourceWords), each space or \s a separator and each optional group
// passed over. None for a word rule, and none for a pattern of NO_READING, in which the naming names nothing.
function heldPlaces(rule) {
  if (!isRegexRule(rule) || NO_READING.test(regexSource(rule))) return [];
  return splitTop(regexSource(rule), '|').map((alternative) => {
    const texts = alternativeItems(spacesAsSeparators(alternative)).filter((item) => item.text !== undefined).map((item) => item.text);
    return { verbRuns: pieceRuns(texts[0] ?? ''), resourceRuns: resourceWords(texts).flatMap((text) => pieceRuns(text, true)) };
  });
}

// The warning of a rule that ksproxy could not read for a path, because namedInPattern ran out of its count.
const TOO_LONG = (path) => `this rule is too long for ksproxy to read for the proxy lock, so the proxy keeps ${path} closed; if a command of this rule needs ${path}, write that command in a shorter rule of its own`;

// The warning of a held word that a path guards.
const HELD = (word, path) => `this rule holds "${word}", but not as plain text that stands apart, so no command names it and the proxy keeps ${path} closed; if it is meant, write it as plain text, with a plain space or an end of the pattern on each side, or a plain "," between resources`;

// The words of a rule without those after "--" of exec, run and debug, which are a command for a container that the
// gate does not test.
function commandPart(words) {
  const dash = words.indexOf('--');
  return CONTAINER_VERBS.has(words[0]) && dash !== -1 ? words.slice(0, dash) : words;
}

// The warnings of the rules that name a thing a path guards (a verb of the path, a word that holds a secret, or both
// create and token) but do not open that path by their reading: allow[N]: this rule names ...; or, for a regex rule,
// that hold it at the verb or a resource place where no command can get it named: allow[N]: this rule holds .... When
// namedInPattern ran out of its count for such a word: allow[N]: this rule is too long for ksproxy to read .... At
// load there is no command, so the pattern and the naming (namedInPattern) decide.
export function lockWarnings(allow, block) {
  if (!Array.isArray(allow)) return [];
  const dead = deadRules(allow, block);
  const states = allow.map((rule, i) => REJECTS.map((entry) => (dead.has(i) ? 'closed' : pathState(entry, rule))));
  const opened = REJECTS.map((entry, e) => states.some((state) => state[e] === 'open'));
  return allow.flatMap((rule, i) => {
    if (dead.has(i)) return [];
    const words = namedWords(rule);
    const unknown = namedWords(rule, null);
    const places = heldPlaces(rule);
    const source = isRegexRule(rule) ? regexSource(rule) : '';
    const unnamed = (word) => namedInPattern(word, source, null) === false;
    // Too long: the rule names the guarded thing if the words not known count as named. A word that the lock would read
    // is always among them.
    const tooLong = (entry) => entry.writes([...words, ...unknown]) !== null;
    // No warning for a path that a rule of the target opens, or that this rule reads but under which the gate refuses
    // every command of it.
    return REJECTS.filter((entry, e) => !opened[e] && states[i][e] === 'closed').flatMap((entry) => {
      const warning = entry.writes(words)
        ?? (tooLong(entry) ? TOO_LONG(entry.name) : null)
        ?? places.map((place) => entry.holds(place.verbRuns, place.resourceRuns, unnamed)).find((text) => text !== null) ?? null;
      return warning === null ? [] : [`allow[${i}]: ${warning}`];
    });
  });
}

// The characters that a regex block rule may start with and that stand for themselves, and the escapes that write a control
// character of the shape check of the arguments (a line break, a tab, a code under 32, 127 to 159).
const PLAIN_CHAR = /[A-Za-z0-9_\-/,=: @%]/;
const CONTROL_CHAR = /[\u0000-\u001f\u007f-\u009f]/;
const CONTROL_ESCAPE = /^\\(?:[nrtvf]|x(?:[01][0-9A-Fa-f]|7[Ff]|[89][0-9A-Fa-f])|u00(?:[01][0-9A-Fa-f]|7[Ff]|[89][0-9A-Fa-f]))/;
const BLOCK_NEVER = {
  control: 'this pattern needs a control character or a line break, but a call with one in an argument is refused before the block list, so it matches nothing',
  kubectl: 'this rule starts with "kubectl", but the words of a call start with the verb, so it can match only a call whose first argument starts with "kubectl"; the gate refuses an unknown verb unless a rule of allow writes it. Write the verb first, for example delete ...',
  capital: 'the first word of this rule has a capital letter, but the verbs of kubectl are in small letters, so it can match only a call whose verb has one; the gate refuses an unknown verb unless a rule of allow writes it. Write the verb in small letters, for example delete ...',
  flag: 'the first word of this rule starts with "-", but the verb must come first, so it can match only a call that starts with a flag, and the gate always refuses such a call. Write the verb first, for example get ... -n shop',
};

// What every match of a regex rule starts with, when that is sure: none for a rule with a top-level "|"; else the plain
// characters from its start (after one ^), without the last one when a count follows it, as { items, ended }, where
// each item is { text, control } and ended says that the pattern holds nothing more (but a closing $).
function leadingText(source) {
  if (splitTop(source, '|').length > 1) return { items: [], ended: false };
  const items = [];
  let i = source.startsWith('^') ? 1 : 0;
  for (;;) {
    const escape = CONTROL_ESCAPE.exec(source.slice(i));
    if (escape !== null) {
      items.push({ text: escape[0], control: true });
      i += escape[0].length;
    } else if (i < source.length && (PLAIN_CHAR.test(source[i]) || CONTROL_CHAR.test(source[i]))) {
      items.push({ text: source[i], control: CONTROL_CHAR.test(source[i]) });
      i += 1;
    } else {
      break;
    }
  }
  if (i < source.length && '*+?{'.includes(source[i])) {
    items.pop();
    return { items, ended: false };
  }
  return { items, ended: i === source.length || (source[i] === '$' && i === source.length - 1) };
}

// Why a block rule can only match a call that the gate refuses, as a key of BLOCK_NEVER, or null when it may match a call
// that runs or when that is not sure. A word rule is judged by its first word. A regex rule by what every match starts
// with (leadingText): a control character in it; else its first word, when the text holds all of it (a space follows or the
// pattern ends) or the problem is in the part it holds (a capital letter, a dash first).
function neverMatches(rule) {
  let word;
  let complete = true;
  if (isRegexRule(rule)) {
    const { items, ended } = leadingText(regexSource(rule));
    if (items.some((item) => item.control)) return 'control';
    const head = items.map((item) => item.text).join('');
    const space = head.indexOf(' ');
    word = space === -1 ? head : head.slice(0, space);
    complete = space !== -1 || ended;
  } else {
    [word] = rule.trim().split(/\s+/);
  }
  if (complete && word === 'kubectl') return 'kubectl';
  if (/[A-Z]/.test(word)) return 'capital';
  return word.startsWith('-') ? 'flag' : null;
}

// block[N]: the texts of BLOCK_NEVER, for each block rule that can only match a call that the gate refuses. A rule of
// allow that writes the verb lets such a call through the gate, so the texts say "can match only", not "blocks nothing".
// Every rule is a text: checkBlock lets no other value through.
export function blockRuleWarnings(block) {
  if (!Array.isArray(block)) return [];
  return block.flatMap((rule, i) => {
    const never = neverMatches(rule);
    return never === null ? [] : [`block[${i}]: ${BLOCK_NEVER[never]}`];
  });
}

export function kubectlArgs(kubeconfigFile, name, args) {
  return ['--kubeconfig', kubeconfigFile, '--context', name, ...args];
}

const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;
const SECRET = /^secrets?([./]|$)/i;
const OUTPUT_OK = /^(json|yaml|wide|name|jsonpath=.+|jsonpath-as-json=.+|custom-columns=.+)$/;
const MANIFEST_FLAGS = new Set(['-f', '--filename', '--patch-file']);
// The flags that pick another cluster, server or login (the session file holds the proxy of every target of the
// session), or another such file: refused under every rule.
const CLOSED_FLAGS = new Set(['--kubeconfig', '--context', '--cluster', '--user', '--server', '-s', '--proxy-url']);
// The closed flags that choose where the call goes, which ksproxy decides for the target (it sets none of them).
const ADDRESS_FLAGS = new Set(['--server', '-s', '--proxy-url']);
// The short flags that take a value in every command, so that the rest of a combined word is their value.
const VALUE_FIRST = new Set(['n', 'l', 'o']);
// The flags that mean the same for every kubectl verb: the only ones a verb outside VERBS takes without a rule naming
// them.
const EVERY_VERB_FLAGS = new Set(['-n', '--namespace']);
// The verbs whose words after "--" are a command for a container.
const CONTAINER_VERBS = new Set(['exec', 'run', 'debug']);
// A word that is a path of this machine or an address.
const PATH_LIKE = /^[/.~]|:\/\//;
const NOT_NAMED = 'no rule of this target names it';

const VERBS = new Set([
  'get', 'describe', 'logs', 'top', 'explain', 'api-resources', 'api-versions', 'version',
  'events', 'auth', 'cluster-info',
  'apply', 'create', 'delete', 'patch', 'replace', 'rollout', 'scale', 'autoscale',
  'label', 'annotate', 'set', 'expose', 'wait', 'diff',
  'cordon', 'uncordon', 'drain', 'taint',
]);

export const READ_VERBS = new Set([
  'get', 'describe', 'logs', 'top', 'explain', 'api-resources', 'api-versions', 'version',
  'events', 'cluster-info',
]);

const FLAGS = new Set([
  // scope and selection
  '-n', '--namespace', '-A', '--all-namespaces', '-l', '--selector', '--field-selector', '--all',
  // output
  '-o', '--output', '-w', '--watch', '--watch-only', '--show-labels', '--show-kind', '--no-headers',
  '--sort-by', '--ignore-not-found', '--chunk-size', '--show-managed-fields', '--output-watch-events',
  '-L', '--label-columns', '--subresource', '--show-events',
  // manifests
  '-f', '--filename', '-R', '--recursive', '--patch-file',
  // logs
  '--follow', '--tail', '--since', '--since-time', '--timestamps', '--previous', '--all-containers',
  '-c', '--container', '--prefix', '--limit-bytes', '--max-log-requests', '--pod-running-timeout',
  '--ignore-errors', '--all-pods',
  // writes
  '--dry-run', '--server-side', '--force-conflicts', '--field-manager', '--validate', '--overwrite',
  '--wait', '--timeout', '--grace-period', '--force', '--cascade', '--now', '--replicas',
  '--current-replicas', '--resource-version', '--type', '-p', '--patch', '--revision', '--to-revision',
  '--for', '--containers', '--request-timeout', '--save-config', '--from-literal',
  '--min', '--max', '--cpu-percent', '--port', '--target-port', '--name', '--protocol', '--labels',
  '--list', '-e', '--env', '--from', '--keys',
  // data files for a ConfigMap, read from the fileRoots of the target
  '--from-file',
  // node maintenance
  '--delete-emptydir-data', '--ignore-daemonsets', '--disable-eviction', '--pod-selector',
  '--skip-wait-for-delete-timeout',
  // explain, api-resources, auth, version, top
  '--api-version', '--namespaced', '--api-group', '--verbs', '--categories', '--cached', '--client',
  '--quiet', '-q', '--sum',
]);

// The real path as the system names it: on macOS in the letters of the disk. A path with a start of MAC_STARTS has none.
function realpathOrNull(p) {
  try {
    const real = dropDataVolume(fs.realpathSync.native(p));
    return process.platform === 'darwin' && MAC_STARTS.some((start) => real.startsWith(`${start}/`)) ? null : real;
  } catch {
    return null;
  }
}

function manifestRefusal(flag, value, manifestRoots, statSync, env) {
  if (value === undefined) return { reason: `the flag ${flag} needs a path`, short: `${flag} needs a path` };
  if (/^https?:\/\//i.test(value) || value === '-') {
    return {
      reason: `${flag} only accepts a local path inside the configured manifestRoots`,
      short: `${flag}: not a local file`,
    };
  }
  if (!Array.isArray(manifestRoots) || manifestRoots.length === 0) {
    return {
      reason: `${flag} is refused because this target has no manifestRoots configured`,
      short: 'no manifestRoots',
      needs: 'set "manifestRoots" on the target',
    };
  }
  const real = realpathOrNull(path.resolve(value));
  if (real === null) return { reason: `${flag} path does not exist: ${value}`, short: `${flag}: file not found` };
  const roots = manifestRoots.map(realpathOrNull).filter((r) => r !== null);
  const inside = roots.some((root) => root === path.sep || real === root || real.startsWith(root + path.sep));
  if (!inside) {
    return { reason: `${flag} path is outside the configured manifestRoots`, short: `${flag}: outside manifestRoots` };
  }
  // Whatever the roots, never ksproxy's own state folder, which holds the private files of keys and kubeconfigs.
  const state = realpathOrNull(rootStateDir(env));
  if (state !== null && (real === state || real.startsWith(state + path.sep))) {
    return { reason: `${flag}: ksproxy's own files are off limits`, short: `${flag}: ksproxy files`, never: true };
  }
  let regular = false;
  try {
    regular = statSync(real).isFile();
  } catch {
    regular = false;
  }
  return regular ? null : {
    reason: `${flag} must name a single file inside the configured manifestRoots, not a directory`,
    short: `${flag}: not a single file`,
  };
}

function flagName(arg) {
  const head = arg.split('=', 1)[0];
  return head.startsWith('--') ? head.replaceAll('_', '-') : head;
}

function flagValue(args, i) {
  const eq = args[i].indexOf('=');
  if (eq !== -1) return { value: args[i].slice(eq + 1), consumed: 0 };
  if (i + 1 < args.length) return { value: args[i + 1], consumed: 1 };
  return { value: undefined, consumed: 0 };
}

// The commands that may read data files: create configmap NAME, or its short form cm, with that word right after the verb.
const FROM_FILE_KINDS = new Set(['configmap', 'cm']);

// The path of a --from-file value, as kubectl reads it: the value without "=", or the part after the one "=" of
// KEY=PATH when both sides are not empty. null for any other form.
function fromFilePath(value) {
  const parts = value.split('=');
  if (parts.length === 1) return value;
  return parts.length === 2 && parts[0] !== '' && parts[1] !== '' ? parts[1] : null;
}

// Why one --from-file may not be used, as { reason, short }, or null. An empty value needs a path too. kubectl reads
// the value as a comma-separated list in which a double quote quotes a field, so a comma or a double quote is refused
// on the whole value, before its form is read.
function fromFileRefusal(args, value, options, named) {
  if (value === undefined || value === '') return { reason: 'the flag --from-file needs a path', short: '--from-file needs a path' };
  if (!named && (args[0] !== 'create' || !FROM_FILE_KINDS.has(args[1]))) {
    return {
      reason: `--from-file is only allowed here as: create configmap NAME --from-file=PATH, or where a rule writes --from-file: ${NOT_NAMED}`,
      short: '--from-file: only create configmap',
    };
  }
  if (value.includes(',') || value.includes('"')) {
    return { reason: '--from-file takes one path: a comma or a double quote is not allowed in it', short: '--from-file: comma or quote' };
  }
  const given = fromFilePath(value);
  if (given === null) return { reason: '--from-file takes PATH or KEY=PATH', short: '--from-file: PATH or KEY=PATH' };
  const {
    fileRoots, protectedList, protectedProblem, env, platform, statSync,
  } = options;
  if (!Array.isArray(fileRoots) || fileRoots.length === 0) {
    return { ...fileRootsRefusal('--from-file', given, fileRoots), needs: 'set "fileRoots" on the target' };
  }
  return fileRootsRefusal('--from-file', given, fileRoots, {
    protectedList, protectedProblem, env, platform, statSync,
  });
}

// Whether a word, or its part after the first "=", has a part (split on ",") that names a secret resource.
function secretWord(arg) {
  const candidates = arg.includes('=') ? [arg, arg.slice(arg.indexOf('=') + 1)] : [arg];
  return candidates.some((candidate) => candidate.split(',').some((part) => SECRET.test(part.trim())));
}

// Whether kubectl takes the next word as the value of this flag word, as the flag loop reads it.
function takesNext(verb, arg) {
  if (arg.includes('=')) return false;
  const name = flagName(arg);
  return name === '-o' || name === '--output' || name === '--from-file'
    || (MANIFEST_FLAGS.has(name) && !(name === '-f' && verb === 'logs'));
}

// The index of the first "--" that stands where a flag may stand, or -1.
function terminatorAt(args) {
  for (let i = 1; i < args.length; i += 1) {
    if (args[i] === '--') return i;
    if (args[i].startsWith('-') && takesNext(args[0], args[i])) i += 1;
  }
  return -1;
}

// Why the arguments cannot be a kubectl command at all, or null.
export function argsRefusal(args) {
  if (!Array.isArray(args) || args.length === 0
    || args.some((a) => typeof a !== 'string' || a === '' || Buffer.byteLength(a) > 4096 || CONTROL.test(a))) {
    return {
      reason: 'arguments must be a non-empty list of non-empty single-line strings without control characters',
      short: 'invalid arguments',
    };
  }
  return null;
}

// The checks of the verb and of the words that only mean something with it. isNamed(i): a rule names args[i].
function verbRefusal(args, isNamed) {
  const verb = args[0];
  if (verb.startsWith('-')) {
    return withAt({ reason: 'put the verb first (for example: get pods -n web); flags go after it', short: 'verb must come first', never: true }, [0]);
  }
  if (verb === 'config') {
    return withAt({
      reason: 'the "config" command is not available through this proxy: it works on the session file of ksproxy, not on the cluster',
      short: 'verb "config" unavailable',
      never: true,
    }, [0]);
  }
  if (!VERBS.has(verb) && !isNamed(0)) {
    return withAt({ reason: `the "${verb}" command is not allowed here: ${NOT_NAMED}`, short: `verb "${clip(verb, 20)}" unavailable` }, [0]);
  }
  // A word that only means something after this verb is opened when the verb and every such word are named: the index
  // of the first such word that is not, or -1.
  const unnamed = (word) => args.findIndex((a, i) => i > 0 && a === word && !(isNamed(0) && isNamed(i)));
  if (verb === 'create' && unnamed('token') !== -1) {
    return withAt({ reason: `"create token" is not allowed here: it would hand out a credential, and ${NOT_NAMED}`, short: 'create token' }, [unnamed('token')]);
  }
  if (verb === 'cluster-info' && unnamed('dump') !== -1) {
    return withAt({
      reason: `"cluster-info dump" is not allowed here: it writes files and dumps cluster state, and ${NOT_NAMED}`,
      short: 'cluster-info dump',
    }, [unnamed('dump')]);
  }
  if (verb === 'auth' && args[1] !== 'can-i' && args[1] !== 'whoami' && !(isNamed(0) && isNamed(1))) {
    return withAt({
      reason: `only "auth can-i" and "auth whoami" are allowed here, or a word after "auth" that a rule writes: ${NOT_NAMED}`,
      short: 'auth: only can-i, whoami',
    }, [Math.min(1, args.length - 1)]);
  }
  if (verb === 'apply' && unnamed('edit-last-applied') !== -1) {
    return withAt({ reason: `"apply edit-last-applied" is not allowed here: it opens an editor, and ${NOT_NAMED}`, short: 'opens an editor' }, [unnamed('edit-last-applied')]);
  }
  return null;
}

// A word of this machine that must be named, for a verb outside VERBS. cp: a word after the verb that is not a flag
// (after "--" no word is one) and holds no ":" is a path. Any other such verb: a word that is not a flag and starts
// with "/", "." or "~", or holds "://", is a path or an address; the words after "--" of exec, run and debug are a
// command for the container and are not looked at.
function localPathRefusal(args, isNamed, dash) {
  const verb = args[0];
  if (VERBS.has(verb)) return null;
  const word = (arg, i) => i > 0 && i !== dash && (dash !== -1 && i > dash || !arg.startsWith('-')) && !isNamed(i);
  if (verb === 'cp') {
    const local = args.findIndex((arg, i) => word(arg, i) && !arg.includes(':'));
    return local !== -1 ? withAt({ reason: 'a path on this machine must be written in the rule for "cp"', short: 'cp: local path not named' }, [local]) : null;
  }
  const end = CONTAINER_VERBS.has(verb) && dash !== -1 ? dash : args.length;
  // kustomize reads a folder, or runs git for an address of any form, so it takes no word that the rule did not write.
  const local = args.slice(0, end).findIndex((arg, i) => word(arg, i) && (verb === 'kustomize' || PATH_LIKE.test(arg)));
  return local !== -1 ? withAt({ reason: `a path on this machine or an address must be written in the rule for "${verb}"`, short: 'path not named' }, [local]) : null;
}

// The refusal of a kustomize command that localPathRefusal let pass: a flag word with "=" that the rule does not
// name, or no folder word under a rule that has an open part after the verb, or under no rule ("any"): kustomize then
// builds the working folder of ksproxy. A folder word is any word after "--", or before it a word that is not a flag
// or the value of one: a flag without "=" that is not in NO_VALUE_FLAGS is read as taking the next word.
function kustomizeRefusal(args, isNamed, dash, rule) {
  // A word after "--" is not a flag, and localPathRefusal has already asked that the rule names it.
  const glued = args.findIndex((arg, i) => i > 0 && arg.startsWith('-') && arg.includes('=') && !isNamed(i));
  if (glued !== -1) {
    return withAt({ reason: `the value of ${flagName(args[glued])} must be written in the rule for "kustomize", as the whole word`, short: 'flag value not named' }, [glued]);
  }
  const end = dash === -1 ? args.length : dash;
  let folder = end < args.length - 1;
  for (let i = 1; i < end && !folder; i += 1) {
    if (!args[i].startsWith('-')) folder = true;
    else if (!args[i].includes('=') && !NO_VALUE_FLAGS.has(args[i])) i += 1;
  }
  if (folder || closedRule(rule, args)) return null;
  return {
    reason: 'give kustomize a folder, written in the rule ("." may be written); without one it builds the working folder of ksproxy',
    short: 'kustomize: no folder',
  };
}

// Whether a rule writes the command whole, with no open part: a word rule without * and ..., or a regex rule with an
// alternative (without "^" and "$") whose pieces are all plain words or groups of them (leadingPlaces) that give the
// command. null (the rule "any") is not.
function closedRule(rule, args) {
  if (rule === null) return false;
  if (!isRegexRule(rule)) return !rule.trim().split(/\s+/).some((token) => token === '*' || token === '...');
  return splitTop(regexSource(rule), '|').some((alternative) => {
    const items = alternativeItems(alternative);
    const pieces = items.filter((item) => item.text !== undefined);
    return items.every((item) => item.optional === undefined && (item.sep ?? 'space') === 'space' && item.words !== null)
      && pieces.length === args.length && pieces.every((item, i) => item.words.includes(args[i]));
  });
}

// The letter of a combined short word that pflag may read as -s or as -f (not for logs, where -f takes no value): the
// letters are read in order, and a letter of VALUE_FIRST, or f, takes the rest as its value. null when there is none.
function bundleFlag(arg, verb) {
  for (const letter of arg.slice(1)) {
    if (letter === 's' || (letter === 'f' && verb !== 'logs')) return letter;
    if (VALUE_FIRST.has(letter)) return null;
  }
  return null;
}

// The check of one flag word at index i, and how many words after it it takes, as { refusal } or { consumed }.
function flagCheck(args, i, isNamed, manifestRoots, options) {
  const verb = args[0];
  const arg = args[i];
  const combined = !arg.startsWith('--') && arg.length > 2 && arg[2] !== '=';
  const letter = combined ? bundleFlag(arg, verb) : null;
  const name = letter === 's' ? '-s' : flagName(arg);
  if (CLOSED_FLAGS.has(name)) {
    return {
      refusal: {
        reason: ADDRESS_FLAGS.has(name)
          ? `the flag ${name} chooses where the call goes, which ksproxy decides for this target, and cannot be given`
          : `the flag ${name} is set by ksproxy for this target and cannot be given`,
        short: `flag ${clip(name, 30)} unavailable`, never: true,
      },
    };
  }
  if (combined) {
    if (!isNamed(i)) {
      return { refusal: { reason: 'write short flags separately (for example "-o json", not "-ojson")', short: 'combined short flags' } };
    }
    // An f there would be -f with its path, which manifestRoots decides, so such a word is refused, named or not.
    if (letter === 'f') {
      return {
        refusal: {
          reason: 'write -f apart from its path (for example "-f FILE"), so that the path is checked against manifestRoots',
          short: 'combined short flags',
          never: true,
        },
      };
    }
    return { consumed: 0 };
  }
  // FLAGS was written for the verbs of VERBS: a verb outside it takes only EVERY_VERB_FLAGS without a rule.
  if (!(VERBS.has(verb) ? FLAGS : EVERY_VERB_FLAGS).has(name) && !isNamed(i)) {
    return { refusal: { reason: `the flag ${name} is not allowed here: ${NOT_NAMED}`, short: `flag ${clip(name, 30)} unavailable` } };
  }
  const { value, consumed } = flagValue(args, i);
  if (name === '-o' || name === '--output') {
    const valueNamed = value !== undefined && isNamed(i + consumed);
    if (value === undefined || (!OUTPUT_OK.test(value) && !valueNamed)) {
      return {
        refusal: {
          reason: 'output format must be one of: json, yaml, wide, name, jsonpath=..., jsonpath-as-json=..., custom-columns=...',
          short: 'output format',
        },
      };
    }
    return { consumed };
  }
  if (MANIFEST_FLAGS.has(name) && !(name === '-f' && verb === 'logs')) {
    const refusal = manifestRefusal(name, value, manifestRoots, options.statSync, options.env);
    return refusal ? { refusal } : { consumed };
  }
  if (name === '--from-file') {
    const refusal = fromFileRefusal(args, value, options, isNamed(i));
    return refusal ? { refusal } : { consumed };
  }
  return { consumed: 0 };
}

// The gate. named[i] is true when the rule that is tried names args[i]; nothing is named by default. A named word
// passes the built-in lists; the shape of the arguments, the verb first, config, the flags of CLOSED_FLAGS and the
// path checks of manifestRoots and fileRoots hold for every word. A refusal that no rule can lift is marked never.
// limitsChecker for one kubectl command: relative words are read from the folder kubectl runs in. A word is walked
// once, since each rule asks again.
export function kubeReach(env) {
  const reach = limitsChecker({ from: process.cwd(), env, relative: true });
  const seen = new Map();
  return (word) => {
    if (!seen.has(word)) seen.set(word, reach(word));
    return seen.get(word);
  };
}

export function hardRefusalDetail(args, manifestRoots, {
  statSync = fs.statSync, fileRoots = [], protectedList, protectedProblem = false, env = process.env, platform = process.platform,
  named = [], rule = null, reach = kubeReach(env),
} = {}) {
  const shape = argsRefusal(args);
  if (shape) return shape;
  const isNamed = (i) => named[i] === true;
  const verbProblem = verbRefusal(args, isNamed);
  if (verbProblem) return verbProblem;

  const verb = args[0];
  const dash = terminatorAt(args);
  // After "--" the words of exec, run and debug are a command for a container, and are not tested.
  const tested = CONTAINER_VERBS.has(verb) && dash !== -1 ? dash : args.length;
  const secret = args.slice(0, tested).findIndex((arg, i) => !isNamed(i) && secretWord(arg));
  if (secret !== -1) {
    return withAt({ reason: `a secret resource is not allowed here: ${NOT_NAMED}`, short: 'secret resource' }, [secret]);
  }

  const options = {
    fileRoots, protectedList, protectedProblem, env, platform, statSync,
  };
  for (let i = 1; i < args.length; i += 1) {
    if (!args[i].startsWith('-')) continue;
    if (args[i] === '--') {
      // pflag takes "--" as the value of a flag that waits for one, so the word before it may not be a flag. A verb
      // outside the list that a rule names brings its "--" (exec POD -- COMMAND).
      const dashNamed = isNamed(i) || (isNamed(0) && !VERBS.has(verb));
      const afterFlag = args[i - 1].startsWith('-');
      if (dashNamed && !afterFlag) break;
      return withAt({ reason: '"--" must be written in a rule, after a word that is not a flag', short: 'bare "--"', ...(afterFlag ? { never: true } : {}) }, [i]);
    }
    const result = flagCheck(args, i, isNamed, manifestRoots, options);
    if (result.refusal) return withAt(result.refusal, [i]);
    i += result.consumed;
  }
  // Whatever the verb and the flag, such as --from-env-file or --cert: a word that no rule names is never a path into
  // ksproxy's own state folder or into /proc, /dev/fd or /sys, also not a relative one from the folder kubectl runs in.
  for (const [i, arg] of args.slice(0, tested).entries()) {
    const reached = isNamed(i) ? null : reach(arg);
    if (reached === 'system') {
      return withAt({ reason: `"${arg}" has a part in /proc, /dev/fd or /sys, which is refused: no rule of this cluster writes it`, short: 'system path' }, [i]);
    }
    if (reached === 'state') {
      return withAt({ reason: `"${arg}" is a path into ksproxy's own files, which are off limits: no rule of this cluster writes it`, short: 'ksproxy files' }, [i]);
    }
    if (reached === 'many') return withAt({ reason: 'too many paths in one word to check', short: 'too many paths' }, [i]);
  }
  return localPathRefusal(args, isNamed, dash) ?? (verb === 'kustomize' ? kustomizeRefusal(args, isNamed, dash, rule) : null);
}

export function hardRefusal(args, manifestRoots, options) {
  return hardRefusalDetail(args, manifestRoots, options)?.reason ?? null;
}

// Whether a bind of 127.0.0.1 at port fails because something holds it: a promise of true or false. The bind is
// closed again at once. It makes no connection, so a program that holds the port, such as a start, a ksproxy
// portforward or the ssh tunnel of either, is not reached. Any other error gives false: the listen, or the connection
// that follows, says it. A program on 0.0.0.0 holds the port on Linux; on macOS the bind works, and only a connection
// tells (portListening, portAnswers of src/ports/owner-ports.js).
export const portHeld = (port) => new Promise((resolve) => {
  const server = net.createServer();
  server.once('error', (err) => resolve(err.code === 'EADDRINUSE'));
  server.listen({ port, host: '127.0.0.1' }, () => server.close(() => resolve(false)));
});

export function portListening(port, timeoutMs = 500, connect = net.connect) {
  return new Promise((resolve) => {
    const socket = connect({ port, host: '127.0.0.1' });
    const done = (value) => {
      socket.destroy();
      resolve(value);
    };
    socket.setTimeout(timeoutMs, () => done(false));
    // A connection whose own port is port met itself, which loopback can do at a port of the ephemeral range when
    // nothing listens there: that is no answer.
    socket.once('connect', () => done(socket.localPort !== port));
    socket.once('error', () => done(false));
  });
}

export function probeVersion(port, timeoutMs = 4000) {
  return new Promise((resolve) => {
    const req = http.get({ host: '127.0.0.1', port, path: '/version', timeout: timeoutMs }, (res) => {
      res.resume();
      if (res.statusCode === 200) resolve('up');
      else if (res.statusCode === 401 || res.statusCode === 403) resolve('auth');
      else resolve('fail');
    });
    req.on('timeout', () => {
      req.destroy();
      resolve('fail');
    });
    req.on('error', () => resolve('fail'));
  });
}

const VERSION_LIMIT = 65536;
const CONTROL_RUN = /[\u0000-\u001f\u007f]+/g;

// The doctor answer for a reply of GET /version: the status and the body text.
function versionAnswer(status, text) {
  if (status === 401 || status === 403) return { ok: false, detail: `the cluster refused the credential (HTTP ${status})` };
  if (status !== 200) return { ok: false, detail: `the cluster answered HTTP ${status}` };
  let gitVersion;
  try {
    gitVersion = JSON.parse(text).gitVersion;
  } catch {
    gitVersion = undefined;
  }
  if (typeof gitVersion !== 'string' || gitVersion === '') return { ok: false, detail: 'the cluster gave an answer that is not a version' };
  return { ok: true, detail: `server ${clip(gitVersion.replace(CONTROL_RUN, ' '), 64)}` };
}

// The doctor check: GET /version through the local proxy, nothing else. Never rejects.
export function versionCheck(port, { timeoutMs = 30000, signal } = {}) {
  return new Promise((resolve) => {
    const stop = AbortSignal.any(signal === undefined ? [AbortSignal.timeout(timeoutMs)] : [signal, AbortSignal.timeout(timeoutMs)]);
    const fail = (detail) => resolve({ ok: false, detail });
    const lost = () => fail(stop.aborted ? 'no answer: timed out, or the check was stopped' : 'the proxy does not answer');
    const req = http.get({
      host: '127.0.0.1', port, path: '/version', signal: stop,
    }, (res) => {
      const chunks = [];
      let size = 0;
      res.on('data', (chunk) => {
        size += chunk.length;
        if (size > VERSION_LIMIT) {
          req.destroy();
          fail('the cluster gave an answer that is too long');
        } else {
          chunks.push(chunk);
        }
      });
      res.on('end', () => resolve(versionAnswer(res.statusCode, Buffer.concat(chunks).toString('utf8'))));
      res.on('error', lost);
    });
    req.on('error', lost);
  });
}

function waitForExit(child, ms) {
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, ms);
    child.once('exit', () => {
      clearTimeout(timer);
      resolve();
    });
  });
}

// A signal to a proxy that runs in a group (the screen of start --interactive) and to what it started, such as the credential plugin of a kubeconfig:
// to the process group of its own that openCluster gave it. A child that leads no group, which only a test gives, gets
// the signal alone.
function signalProxy(child, signal) {
  try {
    process.kill(-child.pid, signal);
  } catch {
    child.kill(signal);
  }
}

// The SIGKILL of a proxy, at the end of closeCluster and at the close limit of the kind (onCloseTimeout). A proxy of the
// screen of start --interactive (group) gets it with its process group, so that what it started ends with it. A proxy of ksproxy
// start gets it alone, as before.
export function killProxy({ child, group }) {
  if (group === true) signalProxy(child, 'SIGKILL');
  else child?.kill('SIGKILL');
}

// Stops the proxy (SIGTERM, then SIGKILL after graceMs, whose exit is waited for up to killMs, so that its port is free
// for a new proxy of a reconnect), then closes its own ssh connection (closeMaster, which waits a bounded time for that
// process to be gone, so that its local port is free too), then removes the pid file. The SIGTERM goes to the proxy
// alone: a browser that a login opened lives on. The SIGKILL goes as killProxy sends it. Never throws.
export async function closeCluster(handle, env = process.env, { graceMs = 2000, killMs = 1000 } = {}) {
  const {
    child, tunnel, pidFile, group,
  } = handle ?? {};
  try {
    if (child && child.exitCode === null && child.signalCode === null) {
      child.kill('SIGTERM');
      await waitForExit(child, graceMs);
      if (child.exitCode === null && child.signalCode === null) {
        killProxy({ child, group });
        await waitForExit(child, killMs);
      }
    }
  } catch {
    // never throws
  }
  try {
    if (tunnel) await closeMaster(tunnel, env);
  } catch {
    // never throws
  }
  try {
    if (pidFile) fs.rmSync(pidFile, { force: true });
  } catch {
    // never throws
  }
}

// Stop proxies left behind by a start that died without cleaning up.
// Kills a recorded pid only when it is still the same process (start time within 5 s) and it is a proxy: its command
// line contains " proxy ", or, for a kubectl that hides its arguments (the one in k3s shows only its name), the command
// line is exactly the program name the record holds. SIGTERM goes to the proxy alone. The SIGKILL goes to the proxy
// alone too, unless the record says group, a proxy of such a host or the one of the port forwards
// (forward.js): then to its process group, as killProxy does. Removes every pid file it reads.
export async function reapStaleProxies(socketDir, {
  kill = (pid, signal) => process.kill(pid, signal), deadlineMs = 2000,
} = {}) {
  let names;
  try {
    names = fs.readdirSync(socketDir).filter((n) => n.endsWith('.pid'));
  } catch {
    return 0;
  }
  let signalled = 0;
  for (const name of names) {
    const file = path.join(socketDir, name);
    try {
      let record = null;
      try {
        record = JSON.parse(fs.readFileSync(file, 'utf8'));
      } catch {
        record = null;
      }
      const pid = record?.pid;
      const recorded = record?.startedAt;
      if (!Number.isInteger(pid) || pid <= 0 || !Number.isFinite(recorded)) continue;
      try {
        kill(pid, 0);
      } catch {
        continue;
      }
      const started = processStartTime(pid);
      if (started === null || Math.abs(started - recorded) > 5000) continue;
      const command = commandLine(pid);
      if (command === null || !isProxyCommand(command, record.program)) continue;
      try {
        kill(pid, 'SIGTERM');
      } catch {
        continue;
      }
      signalled += 1;
      const deadline = Date.now() + deadlineMs;
      while (!pidGone(pid, kill) && Date.now() < deadline) {
        await new Promise((r) => setTimeout(r, 50));
      }
      if (!pidGone(pid, kill)) {
        try {
          kill(record.group === true ? -pid : pid, 'SIGKILL');
        } catch {
          // already gone
        }
      }
    } finally {
      try {
        fs.rmSync(file, { force: true });
      } catch {
        // best effort
      }
    }
  }
  return signalled;
}

// The text of a port of a tunnel that something holds already, as ksproxy portforward says it.
export const tunnelPortInUse = (port) => `port ${port} of its tunnel is already in use`;

// signal and batch, at a reconnect and for the key alone, go to openMaster of the tunnel: a stop ends that ssh at once, and it cannot
// ask a question. group and stop, only in the screen of start --interactive: the proxy runs in a process group of its own,
// and stop, the stop signal of the run, ends it while open waits for its port or its probe.
// password, for a tunnel with passwordEnv: { askpass, way, value, reconnect }, one login of the helper of the run for
// its ssh (savedPasswordLogin), with signal, never batch. The port of the tunnel is looked at first, as the proxy port
// is: one that something holds or answers on fails with tunnelPortInUse before any ssh, since the ssh would end as it
// does after a wrong password. A failure keeps gaveSecret of that login; an open gives unusedSecrets when ssh never
// asked for the value.
export async function openCluster(target, {
  sessionDir, signal, batch, group = false, stop, password, hide = (text) => text,
}, env = process.env) {
  if (!fs.existsSync(target.kubeconfig)) {
    return { ok: false, error: hide(`kubeconfig not found: ${target.kubeconfig}`) };
  }
  if (await portListening(target.proxyPort)) {
    return { ok: false, error: `port ${target.proxyPort} is already in use` };
  }

  let tunnel = null;
  let unused = {};
  if (target.tunnel) {
    const { localPort } = target.tunnel;
    if (password !== undefined && (await portHeld(localPort) || await portListening(localPort))) {
      return { ok: false, error: tunnelPortInUse(localPort) };
    }
    const socket = socketPath('tun', target.name, env);
    const open = (askpass) => openMaster({
      socket,
      host: target.tunnel.host,
      extra: ['-L', `127.0.0.1:${localPort}:${target.tunnel.remote}`],
      identityFile: target.tunnel.identityFile,
      options: target.tunnel.options,
      signal,
      hide,
      ...(askpass === undefined ? { batch } : { askpass }),
    }, env);
    const opened = password === undefined ? await open() : await savedPasswordLogin({ ...password, signal }, open);
    if (!opened.ok) {
      return { ok: false, error: `ssh tunnel: ${opened.error}`, ...(opened.gaveSecret === undefined ? {} : { gaveSecret: opened.gaveSecret }) };
    }
    tunnel = { host: target.tunnel.host, socket, pid: opened.pid };
    if (opened.unusedSecrets !== undefined) unused = { unusedSecrets: opened.unusedSecrets };
  }

  let child;
  let pidFile = null;
  const onStop = () => signalProxy(child, 'SIGINT');
  const forget = () => stop?.removeEventListener('abort', onStop);
  try {
    const logName = `kube-${target.name}.log`;
    const logFd = fs.openSync(path.join(sessionDir, logName), 'a', 0o600);
    try {
      // With group, in a process group of its own, as a tunnel and an mcp server: a Ctrl-C at the terminal of the screen of
      // start --interactive, which runs every start in one process, never reaches it. It has no terminal then, so a credential step that asks
      // in the terminal cannot ask. Without group, as before: in the group of ksproxy start, with its terminal.
      child = spawn(kubectlBin(env), proxyArgs(target.kubeconfig, target.proxyPort, rejectPaths(target.allow, target.block)), {
        stdio: ['ignore', logFd, logFd],
        env,
        detached: group,
      });
    } finally {
      fs.closeSync(logFd);
    }
    // A stop of the run from now on, while open waits for the port or the probe, sends SIGINT to the group of the
    // proxy at once: what a Ctrl-C at the terminal gives a proxy of ksproxy start. The open then ends as there: the
    // proxy did not start, or the probe fails. A stop that came before the spawn does nothing here.
    // The listener goes (forget) when the proxy exits or fails to start, since its pid may be another's by then, and
    // when open gives a proxy that runs: from then on closeCluster ends it.
    stop?.addEventListener('abort', onStop);
    let exited = false;
    // In the list of this process (src/start/started.js) while it runs.
    // Without a group also when it has one: what it started, such as the browser of a login, is not ended (closeCluster).
    const unlist = noted(child.pid, { program: kubectlBin(env), group: false });
    child.on('error', () => {
      exited = true;
      forget();
    });
    child.on('exit', () => {
      exited = true;
      unlist();
      forget();
    });
    if (Number.isInteger(child.pid)) {
      const dir = socketDirOf(env);
      ensureDir(dir);
      pidFile = path.join(dir, `kube-${target.name}.pid`);
      const record = {
        pid: child.pid, startedAt: processStartTime(child.pid), program: path.basename(kubectlBin(env)), ...(group ? { group: true } : {}),
      };
      writeFileAtomic(pidFile, `${JSON.stringify(record)}\n`);
    }

    const deadline = Date.now() + 10000;
    let listening = false;
    while (!exited && Date.now() < deadline) {
      if (await portListening(target.proxyPort)) {
        listening = true;
        break;
      }
      await new Promise((r) => setTimeout(r, 250));
    }
    if (!listening) {
      await closeCluster({
        child, tunnel, pidFile, group,
      }, env);
      return { ok: false, error: `kubectl proxy did not start; see ${logName}` };
    }

    const state = await probeVersion(target.proxyPort);
    forget();
    return {
      ok: true, state, child, tunnel, pidFile, ...(group ? { group: true } : {}), ...unused,
    };
  } catch (err) {
    await closeCluster({
      child, tunnel, pidFile, group,
    }, env);
    return { ok: false, error: err.message };
  }
}
