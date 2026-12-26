// A trial of the word test that research/dictionary-draft.md describes. It changes nothing and is not a test of the
// product. Run: node research/draft-test.cjs            (day-one counts)
//              node research/draft-test.cjs --compare   (also checks the small reader against the parser of Node;
//                                                        needs node --expose-internals)
//              node research/draft-test.cjs --list      (every failing text)
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');

const root = path.join(__dirname, '..');
const files = execFileSync('git', ['-C', root, 'ls-files', 'src', 'bin'], { encoding: 'utf8' })
  .split('\n').filter((f) => f.endsWith('.js') && !f.includes('/vendor/'));

// ---- the small reader: every string and template literal of a file, with no parser ---------------------------------------

// A "/" starts a regular expression after these, else it divides.
const BEFORE_REGEX = /(^|[(,=:[!&|?{};+\-*%^~<>]|\b(return|typeof|case|in|of|new|delete|void|throw|yield|await|else|do))\s*$/;

function literals(source) {
  const found = [];
  let line = 1;
  let i = 0;
  let before = ''; // the code seen so far on this stretch, to tell a regular expression from a division
  const unescape = (c) => ({ n: '\n', t: '\t', r: '\r' })[c] ?? c;
  const step = () => { if (source[i] === '\n') line += 1; i += 1; };
  // Reads code until the end, or until the "}" that closes a hole.
  const code = (inHole) => {
    let depth = 0;
    while (i < source.length) {
      const c = source[i];
      const next = source[i + 1];
      if (c === '/' && next === '/') { while (i < source.length && source[i] !== '\n') step(); continue; }
      if (c === '/' && next === '*') { while (i < source.length && !(source[i] === '*' && source[i + 1] === '/')) step(); step(); step(); continue; }
      if (c === '\'' || c === '"') { quoted(c); before = 'x'; continue; }
      if (c === '`') { template(); before = 'x'; continue; }
      if (c === '/' && BEFORE_REGEX.test(before)) {
        step();
        let inClass = false;
        while (i < source.length && source[i] !== '\n' && (inClass || source[i] !== '/')) {
          if (source[i] === '\\') step();
          else if (source[i] === '[') inClass = true;
          else if (source[i] === ']') inClass = false;
          step();
        }
        step();
        before = 'x';
        continue;
      }
      if (c === '{') depth += 1;
      if (c === '}') {
        if (inHole && depth === 0) { step(); return; }
        depth -= 1;
      }
      before = (before + c).slice(-12);
      step();
    }
  };
  const quoted = (quote) => {
    const at = line;
    const compared = COMPARED.test(before);
    let text = '';
    step();
    while (i < source.length && source[i] !== quote && source[i] !== '\n') {
      if (source[i] === '\\') { step(); text += unescape(source[i]); } else text += source[i];
      step();
    }
    step();
    found.push({ line: at, text, compared });
  };
  const template = () => {
    const at = line;
    const compared = COMPARED.test(before);
    let text = '';
    step();
    while (i < source.length && source[i] !== '`') {
      if (source[i] === '\\') { step(); text += unescape(source[i]); step(); continue; }
      if (source[i] === '$' && source[i + 1] === '{') { step(); step(); before = '{'; code(true); text += '${}'; continue; }
      text += source[i];
      step();
    }
    step();
    found.push({ line: at, text, compared });
  };
  code(false);
  return found;
}

// ---- the words of the draft ---------------------------------------------------------------------------------------------

// Words that are allowed in a named context. They are taken out of a text before the words are looked for.
const ALLOWED = [
  /\bEnd\b(?=\s|$|,)/g, // the key
  /\bat the (very )?end\b|\bat its ends\b|\b(starts or )?ends? (with|in|a)\b|\bend of (the |a )?(input|batch|line|stream)\b|\bend part\b|\bline end\b|\bend with\b|\b(its|the) end\b/gi, // a position in a text
  /\b(an |the |no |each )?ending\b( \+\S+| of a rule)?|\bendings\b/gi, // the part of a rule
  /\bblock rules?\b|\bblock\[\$\{\}\]|\b"?block"?(?=:)/gi, // the block list of a target
  /\bclient configuration( file)?\b|\bconfiguration folder\b|\b(cluster|secure|query|ssh) settings\b/gi,
  /\bEXIT\b|\bQUIT\b|\bKILL\b|\bCANCEL\b|\bDROP\b/g, // words of a database client
  /"require"|\brequire-[\w-]+/g, // the value of "tls", and a word of a browser policy
];

// Never checked, by rule: real responses and codes are not ksproxy's sentences. These parts are taken out of every text.
const FROZEN = [
  /\b(OPENING|UP|DOWN|SKIPPED|WARN|REVIEW|REOPEN|STARTED|READY|EXPOSED|CLOSING|CLOSED|DENIED|ERROR|TIMEOUT|OK|FAIL)\b/g, // status words
  /(?<![\w-])--[a-z][\w-]*/g, // flags
  /\b[a-z0-9]+(_[a-z0-9]+)+\b/g, // event, tool and argument names
  /\bexit (\$\{\}|-?\d+)|\bHTTP (\$\{\}|\d{3})|\bE[A-Z]{3,}\b/g, // exit, HTTP and system codes
];
// A text given to one of these is compared with what another program says.
const COMPARED = /\.(includes|startsWith|endsWith|indexOf|split)\($/;

// name, pattern of the words not to use. A word here is wrong wherever it is not allowed above.
const BANNED = [
  ['refused', /\b(not allowed|never allowed|not permitted|denied|rejected|rejects|forbidden|blocked|blocks)\b/i],
  ['closed / stopped (not "end")', /(?<![\w-])(end|ends|ended|ending)(?![\w-])/i],
  ['closed / stopped (not "quit", "kill", "terminate", "shut down")', /\b(quit|quits|kill|killed|terminate[sd]?|shut(ting)? down)\b/i],
  ['target (not "endpoint")', /\bendpoints?\b/i],
  ['inventory / settings of another program (not "config")', /\b(config|configuration|settings)\b/i],
  ['allowlist', /\ballow list\b|\bwhitelist/i],
  ['folder', /\b(directory|directories|dir)\b/i],
  ['answer', /\b(reply|replies|response|responses)\b/i],
  ['agent', /\bassistant\b/i],
  ['reviewer (not "model")', /\bmodel (refused|approved|only)\b|^model$/i],
  ['you / the user (not "the owner")', /\bthe owner\b/i],
  ['cannot (not "unable", "failed to")', /\bunable to\b|\bfailed to\b/i],
  ['not found (not "no such")', /\bno such\b/i],
  ['needs (not "is needed", "requires")', /\b(is|are) needed\b|\brequires?\b/i],
  ['timed out after', /\btook longer than\b|\bdid not finish within\b|\banswered? in time\b|\banswer [\w ]*in time\b/i],
  ['cut (not "left out", "truncated")', /\bwas left out\b|\btruncated\b|\bshortened\b/i],
  ['does not answer', /\bis not answering\b|\bnot reachable\b|\bunreachable\b/i],
  ['variable', /\benv var\b/i],
  // The forms that a test can check without knowing what a text is.
  ['form: no "(s)"', /\w\((s|es)\)/],
  ['form: WARN, not WARNING:', /^WARNING:/],
  ['form: no contractions', /\b(can't|don't|isn't|doesn't|won't|didn't|couldn't)\b/i],
];

// A whole file whose strings are a program for another tool, not words of ksproxy.
const CODE_FILES = ['src/kinds/mongodb/script.js'];
// One piece of program text in a file that also holds words.
const CODE_TEXTS = [/^to_char\(|^case when /, /\bkill -KILL\b/];

function problems(text) {
  if (CODE_TEXTS.some((pattern) => pattern.test(text))) return [];
  let left = text;
  for (const allowed of [...FROZEN, ...ALLOWED]) left = left.replace(allowed, ' ');
  return BANNED.filter(([, pattern]) => pattern.test(left)).map(([name]) => name);
}

// Only a text of more than one word is read: a single token is a code value, a flag or a name.
const isText = (text) => /\S\s+\S/.test(text.trim()) && /[A-Za-z]{2}/.test(text);

// ---- run ----------------------------------------------------------------------------------------------------------------

const records = JSON.parse(fs.readFileSync(path.join(__dirname, 'messages.json'), 'utf8')).records;
const surfaceAt = new Map(records.map((r) => [`${r.file}:${r.line}`, r.surface]));
const fails = [];
let read = 0;
for (const file of files.filter((f) => !CODE_FILES.includes(f))) {
  for (const { line, text, compared } of literals(fs.readFileSync(path.join(root, file), 'utf8'))) {
    if (compared || !isText(text)) continue;
    read += 1;
    const names = problems(text);
    if (names.length > 0) fails.push({ file, line, text, names, surface: surfaceAt.get(`${file}:${line}`) ?? 'not a text of messages.json' });
  }
}
const tally = (list) => [...list.reduce((m, k) => m.set(k, (m.get(k) ?? 0) + 1), new Map())].sort((a, b) => b[1] - a[1]);
// A known failure is written as file + text, so that a moved line does not change the list.
const known = new Map(fails.map((f) => [`${f.file}\0${f.text}`, f]));
console.log('files', files.length, 'texts read', read, 'failing places', fails.length, 'known-list entries', known.size);
console.log('by surface', tally([...known.values()].map((f) => f.surface)));
console.log('by word', tally([...known.values()].flatMap((f) => f.names)));
if (process.argv.includes('--list')) for (const f of fails) console.log(`${f.file}:${f.line} [${f.names.join('; ')}] ${JSON.stringify(f.text.slice(0, 160))}`);

if (process.argv.includes('--compare')) {
  const acorn = require('internal/deps/acorn/acorn/dist/acorn');
  let parser = 0;
  let missed = 0;
  let extra = 0;
  for (const file of files) {
    const source = fs.readFileSync(path.join(root, file), 'utf8');
    const want = [];
    const walk = (n) => {
      if (n.type === 'Literal' && typeof n.value === 'string') want.push(n.value);
      if (n.type === 'TemplateLiteral') want.push(n.quasis.map((q) => q.value.cooked ?? q.value.raw).join('${}'));
      for (const v of Object.values(n)) for (const c of [v].flat()) if (c && typeof c.type === 'string') walk(c);
    };
    walk(acorn.parse(source, { ecmaVersion: 'latest', sourceType: 'module', allowHashBang: true }));
    const wanted = want.filter(isText);
    const got = literals(source).map((l) => l.text).filter(isText);
    parser += wanted.length;
    const left = new Map();
    for (const t of got) left.set(t, (left.get(t) ?? 0) + 1);
    for (const t of wanted) { if (left.get(t) > 0) left.set(t, left.get(t) - 1); else missed += 1; }
    extra += [...left.values()].reduce((a, b) => a + b, 0);
  }
  console.log('compare: parser texts', parser, 'missed by the small reader', missed, 'read in excess', extra);
}
