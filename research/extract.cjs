// Throwaway script of the research in research/language.md. It reads, and changes nothing outside research/.
// Run: node --expose-internals research/extract.cjs        (the parser is the acorn that Node carries for its REPL)
// Output: research/messages.json (every text) and, with --debug FILE, every string that was left out and why.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const acorn = require('internal/deps/acorn/acorn/dist/acorn');

const root = path.join(__dirname, '..');
const files = execFileSync('git', ['-C', root, 'ls-files', 'src', 'bin', 'site/install.sh'], { encoding: 'utf8' })
  .split('\n').filter(Boolean);
const jsFiles = files.filter((f) => /\.(js|mjs|cjs)$/.test(f) && !f.includes('/vendor/'));

const records = [];
const dropped = [];

// ---- helpers ----------------------------------------------------------------------------------------------------------

const calleeName = (node) => {
  if (!node) return '';
  if (node.type === 'Identifier') return node.name;
  if (node.type === 'MemberExpression') {
    const object = calleeName(node.object);
    const property = node.computed ? '[]' : node.property.name ?? '';
    return object ? `${object}.${property}` : property;
  }
  if (node.type === 'ChainExpression') return calleeName(node.expression);
  return '';
};
const lastPart = (name) => name.split('.').pop();
const keyName = (prop) => (prop.key.type === 'Identifier' ? prop.key.name : String(prop.key.value ?? ''));

// The text of a string expression, holes kept as ${source}. A choice of two texts stays a hole; each choice is a text of its own.
function textOf(node, source) {
  if (node.type === 'Literal' && typeof node.value === 'string') return node.value;
  if (node.type === 'TemplateLiteral') {
    let out = '';
    node.quasis.forEach((q, i) => {
      out += q.value.cooked ?? q.value.raw;
      if (i < node.expressions.length) out += `\${${source.slice(node.expressions[i].start, node.expressions[i].end)}}`;
    });
    return out;
  }
  if (node.type === 'BinaryExpression' && node.operator === '+') {
    const part = (side) => textOf(side, source) ?? `\${${source.slice(side.start, side.end)}}`;
    if (!holdsString(node)) return null;
    return part(node.left) + part(node.right);
  }
  return null;
}
function holdsString(node) {
  if (node.type === 'Literal') return typeof node.value === 'string';
  if (node.type === 'TemplateLiteral') return true;
  if (node.type === 'BinaryExpression' && node.operator === '+') return holdsString(node.left) || holdsString(node.right);
  return false;
}

// The text without its holes: what is fixed in it.
const fixedPart = (text) => text.replace(/\$\{(?:[^{}]|\{(?:[^{}]|\{[^{}]*\})*\})*\}/g, ' ');

// ---- what reaches a person or an agent --------------------------------------------------------------------------------

const SINKS = /^(say|note|warn|refuse|fail|die|refusal|print|write|err|out|log|error|title|heading|panel|reply|answer|failure|told|tell|ask|question|complain|problem|push)$/i;
const DISPLAY_KEYS = /^(description|title|label|text|message|reason|short|note|hint|help|status|state|word|what|fix|fixes|reasons|warning|warnings|error|detail|details|summary|header|name_shown|aria-label|placeholder|alt|heading|head|purpose|instructions|question|prompt|empty|usage)$/i;
const STRING_OPS = /^(includes|startsWith|endsWith|indexOf|lastIndexOf|split|replace|replaceAll|match|matchAll|test|has|get|set|delete|add|on|once|off|emit|addEventListener|removeEventListener|getAttribute|setAttribute|removeAttribute|querySelector|querySelectorAll|closest|createElement|createElementNS|require|getItem|setItem|readFileSync|existsSync|listen|end|toString|from|getHeader|byteLength|toLocaleString|padStart|padEnd|createHash|createHmac|update|digest|localeCompare)$/;
const PATH_CALLS = /^(path|url|fs|os|crypto|process|Buffer|URL|Intl|document|window|localStorage|net|tls|http|https|dns|childProcess|child_process)\./;
const ERROR_CTOR = /Error$/;
const STATUS_WORD = /^(UP|DOWN|WARN|OK|FAIL|SKIP|SKIPPED|OPENING|CLOSING|CLOSED|DENIED|ERROR|TIMEOUT|REVIEW|ALLOWED|up|down|connecting|stopped|skipped|denied|refused|allowed|expired|revoked|missing|unreadable|ended|idle)$/;

// Text that is a program, a query, a style or a drawing, not words for a reader.
function isCode(text) {
  const t = fixedPart(text).trim();
  return /^(SELECT|INSERT|SET|SHOW|BEGIN|WHENEVER|DECLARE|PRAGMA|EXPLAIN)\b[^a-z]*[A-Z_]{3,}/.test(t)
    || /^#!\/|^\s*(if|for|while|case) \[|\bthen\b[\s\S]*\bfi\b|\bdo\b[\s\S]*\bdone\b|2>&1|>\/dev\/null|\|\| (true|exit)|&& exit|exec "\$|\$\(/.test(t)
    || /^M[\d\s.,a-zA-Z-]{12,}$/.test(t) && /\d/.test(t)
    || /^(const|let|var|await|function|return|import)\b.*[;=({]/.test(t)
    || /\\[dswbn]\+|\(\?:|\[\^/.test(t)
    || /^[\w-]+:\s*[\w#%().,\s-]+;\s*([\w-]+:|$)/.test(t)
    || /^\s*[.#][\w-]+\s*\{/.test(t);
}

function classify(node, parents, text, file) {
  const fixed = fixedPart(text);
  const words = fixed.match(/[A-Za-z]{2,}/g) ?? [];
  if (words.length === 0 && !/[A-Za-z]/.test(fixed)) return { drop: 'no letters (punctuation, escape code, only holes)' };

  // The nearest ancestors that say what the string is for. Template holes, conditionals and arrays are passed through.
  let child = node;
  let sink = null;
  let key = null;
  let variable = null;
  let inError = false;
  let returned = false;
  for (let i = parents.length - 1; i >= 0; i -= 1) {
    const p = parents[i];
    if (p.type === 'ImportDeclaration' || p.type === 'ImportExpression' || p.type === 'ExportAllDeclaration' || p.type === 'ExportNamedDeclaration' && p.source === child) return { drop: 'module path' };
    if (p.type === 'Property' && p.key === child && !p.computed) return { drop: 'object key' };
    if (p.type === 'MemberExpression' && p.property === child) return { drop: 'member key' };
    if (p.type === 'BinaryExpression' && /^(===|!==|==|!=|in|<|>)$/.test(p.operator)) return { drop: 'compared with (a code value)' };
    if (p.type === 'SwitchCase' && p.test === child) return { drop: 'compared with (a code value)' };
    if (p.type === 'UnaryExpression' && p.operator === 'typeof') return { drop: 'code value' };
    if (p.type === 'Property' && p.value === child && /^(class|className|type|d|viewBox|fill|stroke|rel|href|for|role|autocomplete|data-[\w-]+|accept|content-type|cache-control|encoding|mode|method|flag|flags)$/i.test(keyName(p)) && !/inventory|kinds/.test(file)) return { drop: 'markup, header or option value' };
    if (p.type === 'Property' && p.value === child && key === null) key = keyName(p);
    if (p.type === 'VariableDeclarator' && variable === null && p.id.type === 'Identifier') variable = p.id.name;
    if (p.type === 'AssignmentExpression' && variable === null) variable = calleeName(p.left);
    if (p.type === 'ReturnStatement' || p.type === 'ArrowFunctionExpression' && p.body === child) returned = true;
    if ((p.type === 'CallExpression' || p.type === 'NewExpression') && sink === null) {
      const name = calleeName(p.callee) || (p.callee.type === 'MemberExpression' ? p.callee.property.name : '');
      const last = lastPart(name);
      if (p.arguments.includes(child)) {
        if (p.type === 'NewExpression' && ERROR_CTOR.test(name)) { sink = name; inError = true; break; }
        if (p.type === 'NewExpression' && /^(Set|Map|RegExp|URL)$/.test(name)) return { drop: name === 'RegExp' ? 'regular expression' : 'data list' };
        if (STRING_OPS.test(last) && !/(stdout|stderr|res|out)\./.test(name) && (/^(includes|startsWith|endsWith|indexOf|lastIndexOf|test|match|matchAll|split)$/.test(last) || !/\S\s+\S/.test(text))) return { drop: 'argument of a string, set or event method (a code value)' };
        if (PATH_CALLS.test(name) && !/process\.(stdout|stderr)/.test(name)) return { drop: 'argument of a system call (path, option)' };
        if (/^(spawn|spawnSync|execFile|execFileSync|exec)$/.test(last)) return { drop: 'argument of a program ksproxy starts' };
        sink = name || '(call)';
      }
    }
    child = p;
    if (/Function/.test(p.type) && sink !== null) break;
    if (/Statement$|Declaration$/.test(p.type) && p.type !== 'ReturnStatement') break;
  }
  if (/^[\w.+-]+\/[\w.+*-]+(;\s*[\w-]+=[\w-]+)?$/.test(text) || /^calc\(/.test(text)) return { drop: 'a media type or a style value' };
  if (STATUS_WORD.test(text) && /src\/(log|start|cli|server|web|ports)\//.test(file)) return { why: 'status word (by a fixed list)', sure: false };
  if (isCode(text)) return { drop: 'program, query, style or drawing text' };
  if (/^--?[\w-]+(=\S*)?$/.test(text)) {
    // A flag alone is data, unless it is shown in a list of the usage.
    return { drop: 'a command line flag alone' };
  }
  if (/^\w+:\/\/\S*$/.test(text) || /^[\w.$-]*\/[\w.$/{}-]*$/.test(text.replace(/\$\{[^}]*\}/g, 'x')) && !/\s/.test(text)) return { drop: 'a path or an address alone' };

  const spaced = /[A-Za-z\]})][,:;.!?]?\s+\S*[A-Za-z]/.test(text.trim()) || /\s/.test(text.trim()) && words.length >= 1;
  const sinkLast = sink === null ? '' : lastPart(sink);
  const shownBySink = inError || SINKS.test(sinkLast) || /(stdout|stderr)\.write$|^console\./.test(sink ?? '');
  const shownByKey = key !== null && DISPLAY_KEYS.test(key);
  const shownByName = variable !== null && /(TEXT|WORDS|MESSAGE|WARN|NOTE|HINT|HELP|LABEL|TITLE|HEADER|STATUS|REFUS|REASON|USAGE|PROBLEM|LINE|SAID|PROMPT|QUESTION|ERROR|FAILED|ENDED|_NEEDS_|NAMES_)/i.test(variable) && /^[A-Z0-9_]+$|Text$|Line$|Note$|Warn/.test(variable);
  const inWords = /src\/web\/page\/(words|commands)\.js$/.test(file);

  if (spaced) {
    if (words.length >= 2) return { why: shownBySink ? `argument of ${sinkLast || 'an error'}` : shownByKey ? `value of ${key}` : shownByName ? `constant ${variable}` : returned ? 'returned text of several words' : 'text of several words', sure: shownBySink || shownByKey || shownByName || returned || inWords };
    if (shownBySink || shownByKey || shownByName || returned || inWords) return { why: 'one word with other signs, in a place that shows', sure: true };
    return { why: 'one word with other signs', sure: false };
  }
  // One token. Shown only where the place says so, or the token looks like a status word or a label.
  if (/^[a-z]+([A-Z][a-z0-9]*)+$|^[a-z0-9]+(_[a-z0-9]+)+$|^\.|^[\w-]+\.(js|json|log|sock|html|css|ttf|txt|md|tmp|pid|yaml)$/.test(text)) return { drop: 'an identifier or a file name alone' };
  if (inWords && key !== 'class') return { why: 'word of the page word list', sure: true };
  if (/^[A-Z]{2,}[A-Z ]*$/.test(text) && (shownByKey || shownByName || shownBySink || /STATUS|HEADER|COLUMN|WORD|EVENT/i.test(variable ?? '') || /log-format|start-table|screen\//.test(file))) return { why: 'status word or column header', sure: true };
  if (/^[A-Z][a-z]+$/.test(text) && (/src\/web\/page\//.test(file) || shownByKey)) return { why: 'label', sure: true };
  if ((shownByKey && /^(label|title|status|short|reason|word|hint|header|aria-label|placeholder|state)$/i.test(key)) || (shownBySink && (inError || /^(say|note|warn|refuse)$/.test(sinkLast)))) return { why: `one word as ${key ?? sinkLast}`, sure: true };
  return { drop: 'one token in no place that shows (a code value, a command word of a rule list)' };
}

// ---- surface, kind, reader --------------------------------------------------------------------------------------------

function surfaceOf(file, text, info) {
  if (file === 'site/install.sh') return 'install script';
  if (file.startsWith('src/web/')) return 'web page';
  if (info.agentGuide) return 'agent guide';
  if (file === 'src/inventory/all-projects.js' && !info.thrown) return 'MCP to agent';
  if (file.startsWith('src/start/screen/')) return 'screen';
  if (/doctor|src\/cli\/validate\.js/.test(file)) return 'doctor';
  if (info.help) return 'help';
  if (/src\/log\//.test(file)) return 'log';
  if (/src\/server\/(tools|mcp|mcp-all|session-tools|broker|exec|expose|listen|token)\.js$/.test(file)) return info.thrown && !/mcp|tools/.test(file) ? 'cli error' : 'MCP to agent';
  if (/src\/rules\/(allowlist|block|spans|review)\.js$/.test(file) || info.ruleWords) return 'refusal of a call';
  if (info.thrown) return 'cli error';
  if (/src\/kinds\//.test(file) && info.toolDef) return 'MCP to agent';
  return 'cli output';
}

function kindOf(text, info, surface) {
  const t = text.trim();
  const around = `${info.sink ?? ''} ${info.key ?? ''} ${info.variable ?? ''} ${info.fn ?? ''}`;
  if (info.help) return 'help';
  if (/\?(\s*\(?y\/n\)?|\s*\[y\/N\])?:?\s*$/i.test(t) && /[A-Za-z]{2}/.test(t) && /y\/n|\?\s*$/i.test(t) || /\((typed )?hidden[^)]*\):\s*$/.test(t)) return 'question';
  if (/\bWARN\b/.test(t) && !/^WARN$/.test(t) || /^warning\b/i.test(t) || /warn/i.test(around)) return 'warning';
  if (/^[A-Z]{2,}[A-Z ]*$/.test(t) || /status word/.test(info.why)) return 'status';
  if (surface === 'screen' && /\b(Esc|Enter|PgUp|PgDn|Tab|tab|space)\b|↑↓|^ ?[a-z?/] [a-z]+/.test(t)) return 'key hint';
  if (info.ruleWords || /refused|not allowed|is closed|\bdeny|\bdenied|read-only|may not|not exposed/i.test(t) || /refus/i.test(around) || info.errorClass === 'AllowError') return 'refusal';
  if (info.errorClass !== null || /^error:|cannot |could not |failed|^unknown |invalid | must |is not set|not found|is missing|^\$\{where\}/i.test(t) || /problem|error|\bfail/i.test(around)) return 'error';
  if (info.key === 'description') return 'help';
  if (/^(note|hint):|^(Run|See|Use|Set|Add|Ask|Check|Start|Open|run|see|use|set|add) |: run |; run /.test(t) || /note|hint|fix/i.test(around)) return 'note';
  const count = (t.match(/[A-Za-z]{2,}/g) ?? []).length;
  if (count <= 4 && !/[.!]$/.test(t)) return surface === 'web page' || surface === 'screen' || /^[A-Z]/.test(t) || info.key !== null && /label|title|header/i.test(info.key) ? 'label' : 'fragment';
  return 'note';
}

function readerOf(surface, kind, info) {
  if (info.toolDef || surface === 'agent guide') return 'agent';
  if (surface === 'MCP to agent' || surface === 'refusal of a call' || surface === 'log') return 'both';
  return 'person';
}

// ---- walk -------------------------------------------------------------------------------------------------------------

const HELP_FN = /usage|help/i;

for (const file of jsFiles) {
  const source = fs.readFileSync(path.join(root, file), 'utf8');
  const tree = acorn.parse(source, { ecmaVersion: 'latest', sourceType: 'module', locations: true, allowHashBang: true });
  const parents = [];
  const visit = (node, skipString) => {
    const isString = holdsString(node) && (node.type === 'Literal' || node.type === 'TemplateLiteral' || node.type === 'BinaryExpression');
    if (isString && !skipString) {
      const text = textOf(node, source);
      if (text !== null) emit(file, node, parents, text);
    }
    parents.push(node);
    for (const name of Object.keys(node)) {
      const value = node[name];
      const children = Array.isArray(value) ? value : [value];
      for (const c of children) {
        if (!c || typeof c.type !== 'string') continue;
        // The parts of a joined text are in it already; what stands in a hole is a text of its own.
        const part = node.type === 'BinaryExpression' && node.operator === '+' && isString
          && (c.type === 'Literal' || c.type === 'TemplateLiteral' || c.type === 'BinaryExpression' && c.operator === '+');
        visit(c, part);
      }
    }
    parents.pop();
  };
  visit(tree, false);
}

function emit(file, node, parents, text) {
  const line = node.loc.start.line;
  const got = classify(node, parents, text, file);
  if (got.drop) { dropped.push({ file, line, text, why: got.drop }); return; }
  let errorClass = null;
  let sink = null;
  let key = null;
  let variable = null;
  let fn = null;
  for (let i = parents.length - 1; i >= 0; i -= 1) {
    const p = parents[i];
    if (p.type === 'NewExpression' && ERROR_CTOR.test(calleeName(p.callee)) && errorClass === null) errorClass = calleeName(p.callee);
    if (p.type === 'CallExpression' && sink === null) sink = calleeName(p.callee);
    if (p.type === 'Property' && key === null) key = keyName(p);
    if (p.type === 'VariableDeclarator' && variable === null && p.id.type === 'Identifier') variable = p.id.name;
    if (p.type === 'FunctionDeclaration' && fn === null) fn = p.id?.name ?? null;
  }
  const names = parents.map((p) => (p.type === 'Property' || p.type === 'MethodDefinition' ? keyName(p) : p.type === 'VariableDeclarator' || p.type === 'FunctionDeclaration' ? p.id?.name ?? '' : '')).join(' ');
  const info = {
    errorClass,
    fn,
    agentGuide: /agentSection|agentMd|toolBullet|cutHint|blockLines/i.test(names) || /src\/cli\/agent-md\.js$/.test(file) && /^(#|- )/.test(text),
    thrown: errorClass !== null,
    sink,
    key,
    variable,
    help: HELP_FN.test(`${variable ?? ''} ${fn ?? ''}`) || /USAGE|HELP/.test(variable ?? '') || /src\/web\/page\/commands\.js$/.test(file),
    toolDef: key === 'description' && /tool|definition|TARGETS|inputSchema|SCHEMA/i.test(parents.map((p) => (p.type === 'Property' ? keyName(p) : p.type === 'VariableDeclarator' ? p.id.name ?? '' : '')).join(' ')),
    ruleWords: /src\/rules\/(allowlist|block)\.js$|src\/kinds\/.*(rules|words|block)[\w-]*\.js$/.test(file)
      || /refus/i.test(`${fn ?? ''} ${sink ?? ''}`) || errorClass === 'AllowError',
  };
  const surface = surfaceOf(file, text, info);
  info.why = got.why;
  const kind = kindOf(text, info, surface);
  records.push({
    file, line, text, surface, kind, reader: readerOf(surface, kind, info), sure: got.sure, why: got.why,
  });
}

// Names that are keys or identifiers in the code and are still read: the names and arguments of the MCP tools, the fields of a
// log line (ksproxy log --log-format json) and the event names in them.
const seen = new Set();
const extra = (file, node, text, surface, why) => {
  if (seen.has(`${surface} ${why} ${text}`)) return;
  seen.add(`${surface} ${why} ${text}`);
  records.push({
    file, line: node.loc.start.line, text, surface, kind: 'name', reader: surface === 'log' ? 'both' : 'agent', sure: true, why,
  });
};
for (const file of jsFiles) {
  const tree = acorn.parse(fs.readFileSync(path.join(root, file), 'utf8'), { ecmaVersion: 'latest', sourceType: 'module', locations: true, allowHashBang: true });
  const each = (node) => {
    if (node.type === 'ObjectExpression') {
      const props = node.properties.filter((p) => p.type === 'Property');
      const get = (n) => props.find((p) => keyName(p) === n)?.value;
      const name = get('name');
      const schema = get('inputSchema');
      if (schema && name?.type === 'Literal') extra(file, name, name.value, 'MCP to agent', 'tool name');
      if (schema?.type === 'ObjectExpression') {
        const inner = schema.properties.find((p) => p.type === 'Property' && keyName(p) === 'properties')?.value;
        for (const p of inner?.properties ?? []) if (p.type === 'Property') extra(file, p, keyName(p), 'MCP to agent', 'tool argument name');
      }
      const event = get('event');
      if (event) {
        for (const p of props) extra(file, p, keyName(p), 'log', 'log field');
        if (event.type === 'Literal') extra(file, event, event.value, 'log', 'log event name');
      }
    }
    for (const key of Object.keys(node)) {
      for (const c of [node[key]].flat()) if (c && typeof c.type === 'string') each(c);
    }
  };
  each(tree);
}

// The page: the text nodes of its HTML. The install script: what its die and printf lines and npm_line say.
for (const file of files.filter((f) => f.endsWith('.html') || f.endsWith('.css') || f.endsWith('.sh'))) {
  const lines = fs.readFileSync(path.join(root, file), 'utf8').split('\n');
  lines.forEach((l, i) => {
    const found = [];
    if (file.endsWith('.html')) for (const m of l.matchAll(/<title>([^<]+)<\/title>/g)) found.push(m[1]);
    if (file.endsWith('.css')) for (const m of l.matchAll(/content:\s*(["'])(.*?)\1/g)) if (/[A-Za-z]{2,}/.test(m[2])) found.push(m[2]);
    if (file.endsWith('.sh') && !/^\s*#/.test(l) && /\b(die|printf|echo)\b|npm_line=|say /.test(l)) {
      for (const m of l.matchAll(/"((?:[^"\\]|\\.)*)"|'([^']*)'/g)) {
        const t = m[1] ?? m[2];
        if ((t.match(/[A-Za-z]{2,}/g) ?? []).length >= 2) found.push(t);
      }
    }
    for (const text of found) {
      const surface = file.endsWith('.sh') ? 'install script' : 'web page';
      records.push({
        file, line: i + 1, text, surface, kind: file.endsWith('.sh') ? (/could not|cannot|no |not /i.test(text) ? 'error' : 'note') : 'label', reader: 'person', sure: true, why: 'read by line pattern (not a parser)',
      });
    }
  });
}

records.sort((a, b) => a.file.localeCompare(b.file) || a.line - b.line);
const head = execFileSync('git', ['-C', root, 'rev-parse', 'origin/main'], { encoding: 'utf8' }).trim();
fs.writeFileSync(path.join(__dirname, 'messages.json'), `{\n"source": "${head}",\n"files": ${files.length},\n"records": [\n${records.map((r) => JSON.stringify(r)).join(',\n')}\n]\n}\n`);
const debug = process.argv.indexOf('--debug');
if (debug > 0) fs.writeFileSync(process.argv[debug + 1], dropped.map((d) => JSON.stringify(d)).join('\n'));

const tally = (list, key) => Object.entries(list.reduce((m, r) => ({ ...m, [r[key]]: (m[r[key]] ?? 0) + 1 }), {})).sort((a, b) => b[1] - a[1]);
console.log('files', files.length, 'js parsed', jsFiles.length, 'records', records.length, 'left out', dropped.length, 'not sure', records.filter((r) => !r.sure).length);
console.log(tally(records, 'surface'));
console.log(tally(records, 'kind'));
console.log(tally(dropped, 'why'));
