import path from 'node:path';
import {
  AllowError, MAX_REGEX_INPUT, SAFE_TOKEN, allowWarnings, checkRawSshCommand, decideNamed, describeAllow, isRegexRule, markedWith, namedInPattern,
  plainWordsRefusal, readerTrace, regexSource, splitCommand, tokenizeSshCommand, withAt,
} from '../../rules/allowlist.js';
import { blockRefusal, blockWarnings, describeBlock } from '../../rules/block.js';
import {
  InventoryError, checkAllow, checkBlock, checkHost, checkIdentityFile, checkKeys, checkReview, checkSecretVariable,
} from '../../inventory/checks.js';
import { minimalEnv } from '../../server/exec.js';
import { isSecretRef } from '../../secrets/secret-file.js';
import { socketPath, sshBin, startCommand } from '../../inventory/paths.js';
import {
  MAX_JUMPS, checkMaster, checkSshOptions, closeMaster, closeStaleSockets, execArgs, jumpPrefix, knownHostsFiles, openMaster,
  parseJump, sshConfigText, zshEqualsWord,
} from './master.js';
import {
  checkInitList, checkInitRuns, initInput, parseInit, usableInit,
} from './init.js';
import { REVIEWED } from '../shared.js';
import { commandPlaces } from '../../rules/spans.js';
import { keyAloneText, notNeeded, savedPasswordLogin } from './password-login.js';
import { ICONS } from '../icons.js';

// The fields of the connection to a server: an ssh target has them, and so has a new server of a port forward
// (src/ports/portforward.js). sshConnection checks them for both.
export const SSH_CONNECTION_KEYS = Object.freeze(['host', 'identityFile', 'options', 'jumps', 'passwordEnv', 'credentials']);
// Every key of an ssh target.
export const SSH_KEYS = Object.freeze(['name', ...SSH_CONNECTION_KEYS, 'init', 'description', 'allow', 'block', 'review']);

// The values of StrictHostKeyChecking with which ssh still asks about an unknown host key or refuses it, in any letter case.
const HOST_KEY_CHECKED = ['yes', 'true', 'ask'];
const HOST_KEY_SETTING = /^stricthostkeychecking=(.*)$/i;

const NEEDS_INIT = 'a word with characters other than letters, digits and _ @ % + = : , . / - needs "init" on a target with jumps, '
  + 'for example "init": ["sh"], because each server on the way would read it';
// The control characters that a command may not hold: C0 but tab, DEL and C1.
const CONTROL_CHAR = /[\u0000-\u0008\u000a-\u001f\u007f-\u009f]/;
// Regex syntax that does not stand for itself when it is not escaped.
const REGEX_SYNTAX = '\\^$*+?()[]{}|.';

// The built-in checks of a command on an ssh target for the words that no rule names: plain words, no first word
// with "-", and, with jumps or init, no word that zsh may rewrite. With jumps and without init a word that is not
// plain is refused even when a rule names it, as each server on the way reads the command.
function commandRefusal(words, named, { jumped, init }) {
  const plain = plainWordsRefusal(words, named);
  if (plain !== null) return plain;
  if (jumped && !init && !words.every((word) => SAFE_TOKEN.test(word))) {
    return withAt({ reason: NEEDS_INIT, short: 'needs init' }, [words.findIndex((word) => !SAFE_TOKEN.test(word))]);
  }
  const equals = (jumped || init) ? words.findIndex((word, i) => !named[i] && zshEqualsWord(word)) : -1;
  if (equals !== -1) {
    return withAt({
      reason: `a word may not start with "=" or contain "==" or ":=" on a target with ${jumped ? 'jumps' : 'init'}`,
      short: 'unsafe "=" word',
    }, [equals]);
  }
  return null;
}

function decideSsh(target, input, env = process.env) {
  const jumped = target.jumps !== undefined;
  const prefix = jumpPrefix(target.jumps);
  if (prefix === null) {
    return {
      allowed: false,
      reason: `this target's jumps are not usable; ask the user to restart ${startCommand(env)}`,
      short: 'jumps not usable',
    };
  }
  let init;
  try {
    init = usableInit(target.init);
  } catch {
    return {
      allowed: false,
      reason: `this target's init is not usable; ask the user to restart ${startCommand(env)}`,
      short: 'init not usable',
    };
  }
  if (jumped && target.allow === 'any') {
    return { allowed: false, reason: 'a target with jumps needs a list of rules, not "any"', short: 'allowlist is "any"' };
  }
  if (init !== undefined && target.allow === 'any') {
    return { allowed: false, reason: 'a target with init needs a list of rules, not "any"', short: 'allowlist is "any"' };
  }
  try {
    if (target.allow === 'any') {
      const command = checkRawSshCommand(input);
      // The block list sees the raw command cut on spaces and tabs, as the words of any other command.
      const blocked = blockRefusal(splitCommand(command), target.block);
      return blocked ?? markedWith({ allowed: true, rule: 'any', command }, () => ({ by: 'any', at: null, marks: [] }));
    }
    const words = splitCommand(input);
    // The block list comes right after the words exist: a blocked command gets the block text, whatever else is wrong with it.
    const blocked = blockRefusal(words, target.block);
    if (blocked !== null) return blocked;
    const where = { jumped, init: init !== undefined };
    const carried = prefix ? { prefix } : {};
    const decision = decideNamed(words, target.allow, (args, named) => commandRefusal(args, named, where));
    if (!decision.allowed) return decision.unmatched ? { ...decision, argv: words, ...carried } : decision;
    return markedWith({
      allowed: true, rule: decision.rule, command: words.join(' '), ...carried,
    }, () => decision.trace);
  } catch (err) {
    if (err instanceof AllowError) return markedWith({ allowed: false, reason: err.message, short: err.short }, () => readerTrace(err));
    throw err;
  }
}

// The words reach a login shell on the server. Only a command that no rule matched comes here, and its words are all
// plain (commandRefusal keeps out quotes, ~, globs and braces), so only an assignment and the words that zsh may
// rewrite remain.
function wordsNotForReview(argv) {
  if (argv.some((w) => w.startsWith('='))) return 'a word starts with "=", which the server\'s shell may expand';
  if (argv.some((w) => w.includes('==') || w.includes(':='))) {
    return 'a word contains "==" or ":=", which the server\'s shell may rewrite';
  }
  if (argv[0].includes('=')) return 'the first word sets an environment variable on the server';
  return null;
}

// The jumps of an entry: undefined when left out, else the list of the jump texts with their words joined by single
// spaces.
function checkJumps(entry, where) {
  const list = entry.jumps;
  if (list === undefined) return undefined;
  if (!Array.isArray(list) || list.length === 0 || list.length > MAX_JUMPS) {
    throw new InventoryError(`${where}: jumps: must be a list of 1 to ${MAX_JUMPS} ssh commands`);
  }
  return list.map((jump, j) => {
    if (typeof jump !== 'string' || jump.trim() === '') {
      throw new InventoryError(`${where}: jumps[${j}]: must be an ssh command, for example "ssh -i .ssh/key user@server"`);
    }
    if (jump.includes('~')) {
      throw new InventoryError(`${where}: jumps[${j}]: "~" is not allowed; a path without a leading "/" starts in the home folder of that login`);
    }
    try {
      const words = tokenizeSshCommand(jump);
      parseJump(words);
      return words.join(' ');
    } catch (err) {
      throw new InventoryError(`${where}: jumps[${j}]: ${err.message}`);
    }
  });
}

// The connection to a server, the fields of SSH_CONNECTION_KEYS of an entry: an ssh target, or a new server of a port
// forward, which both call it, so that each field has the same check and the same message in both. Gives { host }, with
// identityFile, options, jumps and passwordEnv only when they are given; jumps is the list of the jump texts with their
// words joined by single spaces.
export function sshConnection(entry, where) {
  checkHost(entry.host, `${where}: host`);
  const identityFile = checkIdentityFile(entry.identityFile, `${where}: identityFile`);
  const options = checkSshOptions(entry.options, `${where}: options`);
  const jumps = checkJumps(entry, where);
  const passwordEnv = checkPasswordEnv(entry.passwordEnv, `${where}: passwordEnv`, options);
  return {
    host: entry.host,
    ...(identityFile === undefined ? {} : { identityFile }),
    ...(options.length === 0 ? {} : { options }),
    ...(jumps === undefined ? {} : { jumps }),
    ...(passwordEnv === undefined ? {} : { passwordEnv }),
  };
}

// The field passwordEnv of an ssh target, a service tunnel, the tunnel of a cluster or a new server of a port forward,
// at the place at: undefined when left out, else the name of the variable that holds the password of the login (the
// rule of the password of a database target). With it, StrictHostKeyChecking in options (the checked list of the same
// connection) may only be yes, true or ask, in any letter case: with another value ssh would give the password to any
// server that answers at that address.
export function checkPasswordEnv(value, at, options) {
  if (value === undefined) return undefined;
  const name = checkSecretVariable(value, at, 'the password');
  for (const setting of options) {
    const match = HOST_KEY_SETTING.exec(setting);
    if (match !== null && !HOST_KEY_CHECKED.includes(match[1].toLowerCase())) {
      throw new InventoryError(`${at}: options may set StrictHostKeyChecking only to yes, true or ask: with ${match[1]} ssh would give the password to any server that answers`);
    }
  }
  return name;
}

// The opener of a group: (, (?:, (?=, (?!, (?<=, (?<!, (?<name> or a modifier group such as (?i: or (?i-s:.
const GROUP_OPENER_AT = /\((?:\?(?:[:=!]|<[=!]|<[A-Za-z_$][\w$]*>|[a-z]*(?:-[a-z]*)?:))?/y;

// The words that the pattern may write, as the shared naming reads a word: each run of written characters, outside
// classes, between the things that a written word never holds: a space, a group bracket, "|", "^", "$", a quantifier,
// a class, an escape that is a letter, a digit or a space, and the ends. A character is written as it is, when it is
// not regex syntax, or after a backslash; a bare "." stays in the run, as the naming lets it write a dot.
function patternWords(source) {
  const words = [];
  let word = '';
  const cut = () => {
    if (word !== '') words.push(word);
    word = '';
  };
  let i = 0;
  while (i < source.length) {
    const ch = source[i];
    if (ch === '[') {
      cut();
      i += 1;
      while (i < source.length && source[i] !== ']') i += source[i] === '\\' ? 2 : 1;
      i += 1;
    } else if (ch === '\\') {
      const next = source[i + 1];
      if (/[A-Za-z0-9 ]/.test(next)) cut();
      else word += next;
      i += 2;
    } else if (ch === '(') {
      cut();
      GROUP_OPENER_AT.lastIndex = i;
      i += GROUP_OPENER_AT.exec(source)[0].length;
    } else if (ch === '.' || !(REGEX_SYNTAX.includes(ch) || ch === ' ')) {
      word += ch;
      i += 1;
    } else {
      cut();
      i += 1;
    }
  }
  cut();
  return words;
}

// Whether the pattern may name a word that is not plain: one of its words that is not plain has a place where it
// stands alone, as namedInPattern of src/rules/allowlist.js, the reader of the naming itself, sees it. Each distinct word is
// asked once, and the scan stops at the first one that gives true.
function writesNotPlain(source) {
  return [...new Set(patternWords(source))].some((word) => !SAFE_TOKEN.test(word) && namedInPattern(word, source));
}

// The warning of one rule of an ssh target, or null. A word rule with a control character in a token never matches a
// command, as such a command is refused; a line break, a carriage return, a vertical tab or a form feed cuts the rule
// into tokens, as a space does. On a target with jumps and without init a word rule that is not plain never allows
// anything, and a regex rule that writes a character that is not plain allows no command that holds it.
function sshRuleWarning(rule, i, jumpedOnly) {
  const regex = isRegexRule(rule);
  if (!regex && rule.trim().split(/\s+/).some((token) => CONTROL_CHAR.test(token))) {
    return `allow[${i}]: this rule never allows anything: it holds a control character, and a command with a control character is refused`;
  }
  if (!jumpedOnly) return null;
  if (!regex) return ruleIsPlain(rule) ? null : `allow[${i}]: this rule never allows anything: ${NEEDS_INIT}`;
  if (!writesNotPlain(regexSource(rule))) return null;
  return `allow[${i}]: a command with characters other than letters, digits and _ @ % + = : , . / - that this rule allows `
    + 'is refused on a target with jumps without "init"; add "init", for example "init": ["sh"], because each server on the way would read it';
}

// A quantifier at the start of s: its least number of matches and its length; { min: 1, length: 0 } when there is none.
const BRACES = /^\{(\d+)(?:,\d*)?\}/;
const GROUP_OPENER = /^\?(?:(:)|(=|!|<=|<!)|<[^>]*>|[a-z]*(?:-[a-z]*)?:)/;
const ESCAPE = /^\\(?:x[0-9A-Fa-f]{2}|u[0-9A-Fa-f]{4}|c[A-Za-z]|k<[^>]*>|.)/s;
const ESCAPED_CHAR = { t: '\t', n: '\n', r: '\r' };

function quantifier(s) {
  const braces = BRACES.exec(s);
  let length = 0;
  let min = 1;
  if (braces !== null) {
    length = braces[0].length;
    min = Number(braces[1]);
  } else if (s[0] === '*' || s[0] === '?') {
    length = 1;
    min = 0;
  } else if (s[0] === '+') {
    length = 1;
  }
  if (length > 0 && s[length] === '?') length += 1;
  return { min, length };
}

// The pattern of a regex rule (it compiles) as a list of alternatives, each a list of items: a literal (its character,
// for a plain character, a character after a backslash that is not a letter or a digit, and \t, \n and \r), a group
// (a plain group, a group of flags, or a lookaround, with its alternatives), an anchor, or other (a class, a dot, any
// other escape). Each item has min, the least number of times its quantifier lets it match.
function patternTree(source) {
  let at = 0;
  const alternatives = () => {
    const found = [[]];
    while (at < source.length && source[at] !== ')') {
      let item;
      if (source[at] === '|') {
        found.push([]);
        at += 1;
        continue;
      } else if (source[at] === '(') {
        const opener = GROUP_OPENER.exec(source.slice(at + 1));
        at += 1 + (opener === null ? 0 : opener[0].length);
        item = { kind: 'group', look: opener?.[2] !== undefined };
        item.alternatives = alternatives();
        at += 1;
      } else if (source[at] === '[') {
        at += source[at + 1] === '^' ? 2 : 1;
        while (source[at] !== ']') at += source[at] === '\\' ? 2 : 1;
        at += 1;
        item = { kind: 'other' };
      } else if (source[at] === '\\') {
        const [text] = ESCAPE.exec(source.slice(at));
        at += text.length;
        if (text.length === 2 && ESCAPED_CHAR[text[1]] !== undefined) item = { kind: 'literal', ch: ESCAPED_CHAR[text[1]] };
        else item = text.length === 2 && !/[A-Za-z0-9]/.test(text[1]) ? { kind: 'literal', ch: text[1] } : { kind: 'other' };
      } else {
        const ch = source[at];
        at += 1;
        if (ch === '^' || ch === '$') item = { kind: 'anchor' };
        else item = ch === '.' ? { kind: 'other' } : { kind: 'literal', ch };
      }
      const q = quantifier(source.slice(at));
      at += q.length;
      item.min = q.min;
      found.at(-1).push(item);
    }
    return found;
  };
  return alternatives();
}

// The runs of items that every match of the pattern goes through: the one alternative of the pattern, and inside it,
// again and again, the one alternative of a group that must match at least once; never a lookaround, an optional
// group or a group with several alternatives.
function requiredRuns(alternatives, runs = []) {
  if (alternatives.length !== 1) return runs;
  runs.push(alternatives[0]);
  for (const item of alternatives[0]) {
    if (item.kind === 'group' && !item.look && item.min >= 1) requiredRuns(item.alternatives, runs);
  }
  return runs;
}

const isChar = (item, test) => item !== undefined && item.kind === 'literal' && item.min >= 1 && test(item.ch);
const isSpace = (item) => isChar(item, (ch) => ch === ' ');

// The first or last item of a run that every match goes through, past anchors and into a group that must match once.
function edgeItem(items, last) {
  const list = items.filter((item) => item.kind !== 'anchor');
  const item = last ? list.at(-1) : list[0];
  if (item?.kind === 'group' && !item.look && item.min >= 1 && item.alternatives.length === 1) return edgeItem(item.alternatives[0], last);
  return item;
}

// What every warning of a pattern that never matches adds: blockRefusal refuses a command whose words joined by single
// spaces are over MAX_REGEX_INPUT characters for every regex rule, so even such a pattern blocks that command.
const OVER_LIMIT = ` (a command whose words joined are over ${MAX_REGEX_INPUT} characters is blocked by every regex rule anyway)`;

// The text of the warning for a regex block rule that surely never matches, or null. The words of a command hold no
// empty word, no tab and no line break, and are joined by single spaces, so a pattern whose every match must write
// one of these cannot match. Only characters that every match goes through count: no alternative at the top level, no
// class, no optional part and no lookaround. The first fault found is told, in the order start, end, two spaces, tab,
// line break.
function neverMatchesText(source) {
  const text = neverMatchesReason(source);
  return text === null ? null : `${text}${OVER_LIMIT}`;
}

// The warning text without OVER_LIMIT, or null; the checks are those of the comment above neverMatchesText.
function neverMatchesReason(source) {
  const runs = requiredRuns(patternTree(source));
  if (runs.length === 0) return null;
  if (isSpace(edgeItem(runs[0], false))) return 'this pattern starts with a space, which never matches: the words of a command never start with a space';
  if (isSpace(edgeItem(runs[0], true))) return 'this pattern ends with a space, which never matches: the words of a command never end with a space';
  if (runs.some((run) => run.some((item, k) => isSpace(item) && (item.min >= 2 || isSpace(run[k + 1]))))) {
    return 'this pattern writes two spaces in a row, which never match: the words of a command are joined by single spaces';
  }
  if (runs.some((run) => run.some((item) => isChar(item, (ch) => ch === '\t')))) {
    return 'this pattern writes a tab, which never matches: the words of a command hold no tab and are joined by single spaces';
  }
  if (runs.some((run) => run.some((item) => isChar(item, (ch) => ch === '\n' || ch === '\r')))) {
    return 'this pattern writes a line break, which never matches: the words of a command hold no line break';
  }
  return null;
}

// The warning of one block rule that never matches, or null. A word rule with a control character in a token never
// matches, as a command with a control character is refused before the block list. A regex rule gets the warning of
// neverMatchesText.
function blockRuleWarning(rule, i) {
  if (isRegexRule(rule)) {
    const text = neverMatchesText(regexSource(rule));
    return text === null ? null : `block[${i}]: ${text}`;
  }
  if (!rule.trim().split(/\s+/).some((token) => CONTROL_CHAR.test(token))) return null;
  return `block[${i}]: this rule never blocks anything: it holds a control character, and a command with a control character is refused`;
}

// The warnings of start and check: those of every kind (allowWarnings), then those of sshRuleWarning.
function ruleWarnings(target) {
  const block = blockWarnings(target.allow, target.block);
  const slow = block.filter((warning) => warning.startsWith('block['));
  const dead = block.filter((warning) => !warning.startsWith('block['));
  const never = (target.block ?? []).map((rule, i) => blockRuleWarning(rule, i)).filter((warning) => warning !== null);
  const index = (warning) => Number(/^block\[(\d+)\]/.exec(warning)[1]);
  const first = [...slow, ...never].sort((a, b) => index(a) - index(b));
  if (target.allow === 'any') return first;
  const jumpedOnly = target.jumps !== undefined && target.init === undefined;
  return [
    ...first,
    ...allowWarnings(target.allow),
    ...target.allow.map((rule, i) => sshRuleWarning(rule, i, jumpedOnly)).filter((warning) => warning !== null),
    ...dead,
  ];
}

// The line of AGENT.md for a target whose rules may name a word that is not plain.
const NAMED_WORDS_LINE = '- A word of a command that no rule writes out is plain: letters, digits and `_ @ % + = : , . / -`. '
  + 'Quotes, pipes, redirects and other shell syntax pass only in a word that a rule writes, at the place where it writes it; '
  + 'the words are sent joined by single spaces.';

// Whether a rule of the list may name a word that is not plain: a regex rule, or a word rule with such a token. On a
// target with jumps and without init no rule may.
function rulesMayName(target) {
  if (target.jumps !== undefined && target.init === undefined) return false;
  return target.allow.some((rule) => isRegexRule(rule) || !ruleIsPlain(rule));
}

// Whether every token of a word rule but * and ... is a plain word.
function ruleIsPlain(rule) {
  return rule.trim().split(/\s+/).every((token) => token === '*' || token === '...' || SAFE_TOKEN.test(token));
}

// The field init: the shape first, then "any", then the entries (parseInit). The target keeps the clean list.
function checkInit(entry, where, allow) {
  const list = entry.init;
  if (list === undefined) return {};
  try {
    checkInitList(list);
    if (allow === 'any') throw new Error('init: a target with init needs a list of rules, not "any"');
    return { init: parseInit(list) };
  } catch (err) {
    throw new InventoryError(`${where}: ${err.message}`);
  }
}

// The text that goes on the ssh command line: the first entry of init in place of the command when there is init,
// after the prefix of the jumps when there is one.
function sentText(init, decision) {
  const sent = init === undefined ? decision.command : init[0];
  return decision.prefix === undefined ? sent : `${decision.prefix} ${sent}`;
}

export default {
  key: 'ssh',
  flag: 'ssh',
  label: 'ssh',
  glyph: ICONS.ssh,
  word: 'ssh',
  noun: 'ssh server',
  countNoun: 'server(s)',
  sample: [
    {
      name: 'web1',
      host: 'web1.example.com',
      description: 'production web box',
      allow: ['systemctl status *', 'journalctl -u myapp ...', 'df -h'],
    },
  ],
  validate(entry, where, { reviewers }) {
    checkKeys(entry, SSH_KEYS, where);
    const connection = sshConnection(entry, where);
    const allow = checkAllow(entry, where);
    const block = checkBlock(entry, where);
    if (connection.jumps !== undefined && allow === 'any') {
      throw new InventoryError(`${where}: jumps: a target with jumps needs a list of rules, not "any"`);
    }
    return {
      kind: 'ssh',
      name: entry.name,
      ...connection,
      ...checkInit(entry, where, allow),
      description: entry.description ?? '',
      allow,
      block,
      ...checkReview(entry, where, reviewers, allow, { programs: false }),
    };
  },
  // The variable of the saved password, when the entry has one: the first kind that is not brokered and has a secret.
  // The value is looked up and asked for by start as any other secret, and goes only to the ssh that logs in. With an
  // identityFile too, a reconnect, or a start that cannot ask, may go without it (optionalAtReconnect): the key alone is then
  // tried, as before the field, since a key that works must not fail for want of a password it does not need.
  // A key file from a source (src/secrets/credentials.js) is looked up with them, and never optional.
  secrets(target) {
    const keys = [target.identityFile].filter(isSecretRef);
    if (target.passwordEnv === undefined) return { env: keys, files: [] };
    return {
      env: [target.passwordEnv, ...keys], files: [], ...(target.identityFile === undefined ? {} : { optionalAtReconnect: [target.passwordEnv] }),
    };
  },
  // The way of the login with a saved password (src/kinds/ssh/password-login.js), for the memory of start: the target
  // itself, or null without the field.
  passwordWay(target) {
    return target.passwordEnv === undefined ? null : target;
  },
  // The key file and the known hosts files of options (knownHostsFiles), which no local target may reach. The entries
  // of another inventory file come here as they are written; otherSecretFiles keeps the texts that are paths.
  secretFiles(targets) {
    return targets.flatMap((target) => [target.identityFile, ...knownHostsFiles(target.options)])
      .filter((file) => typeof file === 'string');
  },
  // Closes every socket a killed run left in the socket folder, the tunnels of clusters included.
  async reapStale({ socketDir, env }) {
    await closeStaleSockets(socketDir, env);
    return [];
  },
  prepare(targets, { env }) {
    return new Map(targets.map((t) => [t.name, socketPath('ssh', t.name, env)]));
  },
  // The open starts an ssh that can ask its own question on the terminal (a host key, a passphrase): start shows the
  // OPENING line of the target at once, before it.
  sshMayAsk() {
    return true;
  },
  openingMessage(t) {
    return t.jumps ? `${t.host}, then ${t.jumps.length} jump${t.jumps.length === 1 ? '' : 's'}` : t.host;
  },
  // The extras keep the pid of the connection, or null, for close. The key and the settings go to openMaster only:
  // record does not carry them.
  // At a reconnect (ctx.reconnect) the stop signal of the open goes to openMaster, so a stop ends its ssh at once, and
  // that ssh cannot ask a question (batch); at the begin of start and in doctor neither, as before.
  // A target with init then sends one echo through init (checkInitRuns), with the stop signal always, as that ssh does
  // not run in the terminal; when it fails the connection is closed again and the target does not open.
  // A target with passwordEnv (ctx.askpass, from the helper of the project): the login of that helper with the
  // password, ssh asks through it, and the signal ends the ssh at a stop. The password is only ever given to that login.
  // At the begin of start and in doctor every other question goes to the owner's terminal (askpass.other); at a
  // reconnect there is none (other null), so any other question ends the login, and the ssh has no BatchMode=yes, which
  // would switch the password off. A login that ended after it got the value fails with gaveSecret, the name of the
  // secret, so that start can say how to replace it, and its server is not tried again with it in this start
  // (ctx.askpass.memory; a reconnect asks it only whether ssh is too old); a login that never asked for it (a key was enough) opens, with
  // a WARN, and the value is not remembered (unusedSecrets). At a reconnect a target with an identityFile whose value
  // was not found (ctx.missingSecrets, see optionalAtReconnect of secrets) opens as a target without the field: the
  // key alone, batch, also at a start that cannot ask; when that fails, the text says why the password was not given.
  async open(t, {
    env, prepared: socket, signal, reconnect, askpass, secrets, missingSecrets, privateFiles,
  }) {
    // A key file from a source is written to its private file for the ssh that logs in; start removes it with the target.
    const key = isSecretRef(t.identityFile) ? privateFiles.place({
      target: t.name, key: 'identityFile', value: t.identityFile, secrets,
    }) : { path: t.identityFile };
    if (key.error !== undefined) return { ok: false, error: key.error };
    const missing = missingSecrets?.[t.passwordEnv];
    const saved = t.passwordEnv !== undefined && askpass !== undefined && missing === undefined;
    const open = (login) => openMaster({
      socket,
      host: t.host,
      identityFile: key.path,
      options: t.options,
      hide: privateFiles?.hide,
      ...((reconnect === true || missing !== undefined) && !saved ? { signal, batch: true } : {}),
      ...(saved ? { signal, askpass: login } : {}),
    }, env);
    const r = saved ? await savedPasswordLogin({
      askpass, way: t, value: secrets[t.passwordEnv], reconnect: reconnect === true, signal,
    }, open) : await open();
    if (!r.ok && missing !== undefined) return { ok: false, error: keyAloneText(r.error, missing) };
    if (!r.ok) return r.gaveSecret === undefined ? r : { ok: false, error: r.error, gaveSecret: r.gaveSecret };
    const init = usableInit(t.init);
    if (init !== undefined) {
      const check = await checkInitRuns({
        socket, host: t.host, jumps: t.jumps, init, signal,
      }, env);
      if (!check.ok) {
        await closeMaster({ socket, host: t.host, pid: r.pid }, env);
        return { ok: false, error: check.error };
      }
    }
    return {
      ok: true,
      extras: { socket, pid: r.pid },
      ...(r.unusedSecrets === undefined ? {} : { warn: notNeeded(t.passwordEnv), unusedSecrets: r.unusedSecrets }),
    };
  },
  // The check of ksproxy doctor: the control connection that open made is still alive. Nothing runs on the server
  // here; the check of init runs in open.
  async doctor(opened, { env }) {
    const alive = await checkMaster({ socket: opened.socket, host: opened.target.host }, env);
    return alive ? { ok: true, detail: 'connected' } : { ok: false, detail: 'the connection is closed' };
  },
  closeLimit: 'sshCloseMs',
  closeMs: 15000,
  close(o, { env }) {
    return closeMaster({ socket: o.socket, host: o.target.host, pid: o.pid }, env);
  },
  record(o, { reviewed }) {
    return {
      kind: 'ssh',
      name: o.target.name,
      description: o.target.description,
      allow: o.target.allow,
      ...(o.target.block?.length > 0 ? { block: o.target.block } : {}),
      host: o.target.host,
      ...(o.target.jumps ? { jumps: o.target.jumps } : {}),
      ...(o.target.init ? { init: o.target.init } : {}),
      socket: o.socket,
      state: 'up',
      ...(reviewed ? { review: true } : {}),
    };
  },
  sessionFiles(opened) {
    return [{ name: 'ssh_config', text: sshConfigText(opened.map((o) => ({ name: o.target.name, socket: o.socket }))) }];
  },
  downMessage() {
    return 'connection lost';
  },
  backMessage: 'connection is back',
  decide: decideSsh,
  wordPlaces: commandPlaces,
  ruleWarnings,
  wordsNotForReview,
  // With init the first entry goes on the command line and the agent's command on standard input (initInput). A target
  // whose init is not usable throws here: decide refused it before.
  command(target, decision, { dir, env }) {
    const init = usableInit(target.init);
    return {
      program: sshBin(env),
      args: execArgs(path.join(dir, 'ssh_config'), target.name, sentText(init, decision)),
      options: { env: minimalEnv(env), ...(init === undefined ? {} : { input: initInput(init, decision.command) }) },
    };
  },
  async state(target, env) {
    return (await checkMaster({ socket: target.socket, host: target.host }, env)) ? 'up' : 'down';
  },
  checkExtra(target, decision) {
    const init = usableInit(target.init);
    if (init === undefined) {
      return decision.prefix === undefined ? [] : [`sent to ${target.name}: ${decision.prefix} ${decision.command}`];
    }
    return [`sent to ${target.name}: ${sentText(init, decision)}`, `on its standard input: ${initInput(init, decision.command).slice(0, -1)}`];
  },
  toolBullet: '- `ssh_exec { server, command, timeout_seconds? }` - run one command on an ssh server.',
  cutHint: 'tail -n 200, head -n 200, grep -m 50 PATTERN, or wc -l first',
  agentSection(target) {
    const lines = [
      `### ssh server \`${target.name}\`${target.description ? ` - ${target.description}` : ''}`,
      '',
      `- Tool: \`ssh_exec\` with \`server: "${target.name}"\``,
      `- Allowed commands: ${describeAllow(target.allow)}`,
    ];
    if (target.block?.length > 0) {
      lines.push(`- Blocked commands: ${describeBlock(target.block)} (refused whatever is allowed, and never sent to a reviewer)`);
    }
    if (target.allow !== 'any' && rulesMayName(target)) {
      lines.push(NAMED_WORDS_LINE);
      lines.push('- `*` in a rule matches exactly one argument that does not start with `-`; `...` matches any remaining arguments.');
    } else if (target.allow !== 'any') {
      lines.push('- A command is plain words only: letters, digits and `_ @ % + = : , . / -`. No quotes, pipes, redirects, variables or other shell syntax.');
      lines.push('- `*` in a rule matches exactly one argument that does not start with `-`; `...` matches any remaining arguments.');
    }
    if (target.jumps !== undefined) {
      lines.push('- This server is reached through a further ssh step that the user set up; your command runs on the final server.');
    }
    if (target.init !== undefined) {
      lines.push('- Your command runs in a shell that the user set up for this server: it may run as another user or start in another folder.');
    }
    if (target.review === true) lines.push(REVIEWED);
    return lines.join('\n');
  },
  tool: {
    name: 'ssh_exec',
    nameKey: 'server',
    detailKey: 'command',
    detailIsArray: false,
    definition: {
      name: 'ssh_exec',
      description: 'Run one command on an open ssh server. The command is checked against that server\'s allowlist.',
      inputSchema: {
        type: 'object',
        required: ['server', 'command'],
        additionalProperties: false,
        properties: {
          server: { type: 'string', description: 'Target name from list_targets' },
          command: { type: 'string', description: 'Command to run on the server' },
          timeout_seconds: { type: 'integer', minimum: 1, maximum: 600, default: 60 },
        },
      },
    },
  },
};
