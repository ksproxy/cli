import test from 'node:test';
import assert from 'node:assert/strict';
import { prettyOf } from '../src/web/page/pretty.js';

// pretty.js lays out the command of the popup: only white space changes, only outside strings, names and comments.

const strip = (text) => text.replace(/\s/g, '');
const fmt = (text, kind = 'pg') => prettyOf(text, kind).text;

// A small independent reader of the parts that must stay byte for byte.
function keepers(text) {
  const found = [];
  const re = /'(?:[^']|'')*'|"[^"]*"|`[^`]*`|--[^\n\r]*|\/\*[\s\S]*?\*\/|\$\$[\s\S]*?\$\$/g;
  for (const m of text.matchAll(re)) found.push(m[0].trimEnd());
  return found;
}

const SQL = [
  'select a, b from t where x = 1',
  'SELECT a,b FROM t1 INNER JOIN t2 ON t1.id=t2.id LEFT OUTER JOIN t3 ON t3.id = t2.id AND t3.k = 1 WHERE t1.a > 1 AND (t1.b < 2 OR t1.c = 3) GROUP BY a HAVING count(*) > 1 AND sum(x) < 3 ORDER BY a DESC LIMIT 10 OFFSET 5',
  'select * from a natural left join b cross join c full join d using (id) right join e on e.x = a.x',
  'select id from t where id in (select id from u where u.x in (select x from v)) and a = 1',
  'with recursive r(n) as (select 1 union all select n+1 from r where n < 5), s as (select * from r) select * from s',
  'select 1 union select 2 intersect select 3 except select 4',
  'insert into t (a, b) values (1, \'x\'), (2, \'y\') returning id',
  'insert into t select * from u',
  'update t set a = 1, b = \'two\' where id = 3 returning *',
  'delete from t where a between 1 and 5 and b = 2 or c = 3',
  'select case when a and b then 1 else 2 end from t where x = case when y then 1 end and z',
  'select a -- trailing\n, b /* inner */ from t -- end',
  '-- leading\nselect 1; /* between */ select 2; -- after\nselect 3',
  'select a,\n-- own line comment\nb from t\n/* block\n   over lines */\nwhere x = 1',
  'select \'a;b (c) -- not a comment /* nor this */ from where\' as s, "col umn" , `back tick` from "my table"',
  "select 'it''s' , '' , 'x' from t where a = 'select 1; delete from t'",
  'select $$ a; b -- c $$, $tag$ it\'s $$ not over $tag$ from t where x = $1 and y = $2',
  'select $q$ never closed from t',
  'select a from t where b = E\'it\\\'s\' and c = 1',
  'select a from t where b = \'C:\\\' and c = 1',
  'select * from t where a = 1.5e-3 and b = .5 and c = 1e+9 and d = 0x1F',
  'select aaaaaaaaaaaaaaaa, bbbbbbbbbbbbbbbbbb, cccccccccccccccc, ddddddddddddddd from t',
  'select a, b, c, d, e from t',
  'select distinct a, b, c, d, e from t',
  'select distinct on (a, b) a, b, c, d, e from t',
  'select all a, b, c, d, e from t',
  'select (select max(x) from y where y.a = t.a and y.b = 1) as m, b, c, d from t',
  'select a from (select b from (select c from d) x) y',
  'explain select 1; explain update t set a = 1',
  'select a from t for update; insert into t values (1) on conflict (id) do update set a = 2; select 1 is distinct from 2',
  'select left(a, 2), right(b, 3), a.from, t.select from t',
  'select a from t where x in (1, 2, 3) and f(a, (select 1)) = 2',
  'select a from t where ((a and b) or c)',
  'select a from t where a = 1)) and b = 2',
  'select a from t where (a = 1 and (b = 2',
  'select count(*) over (partition by a order by b) from t group by a order by b',
  'select string_agg(a, \',\' order by b) from t',
  'select a from t -- one\n-- two\n-- three',
  'select a from t where x = 1 /* c1 */ /* c2 */ and y = 2',
  'select 1;',
  ';;',
  ';',
  'select ;select',
  '-- only',
  '/* only */',
  '/* nested /* pg */ comment */ select 1',
  '  \n\t select   a  ,  b   from   t  \n\n where  x=1  ',
  'select a, /* c */ b, -- d\n c, d, e from t',
  'select e.a from t e where e.b = 1',
  'select 1 from t left join u on a = b left\njoin v on c = d',
  'select 1 from t order by a, b group by x',
  'select a\u00e9, \u00fcber, \u65e5\u672c from t where n = \'\u00e9\u2713\'',
  'select a from t where b between 1 and 2 and c between 3 and 4 or d',
  'select a, b, c, d from t where a = 1 and b = 2 with',
  'with a as (select 1) update t set x = 1',
  '(select 1) union (select 2)',
  'select (1',
  'select 1) from',
  'select a from t join',
  'select a from t natural',
  'select a from t outer lateral join u',
  'select 1 where a = 1 -- c',
  'select a from t where a = b -- c\nand d = e',
  'insert into t(a) values($1)',
  'select a#b, c from t where d = \'x\'',
  'select 1e+',
  'select x from t where a = \'a\\\'\' and b = "c\\"d"',
];

const MY = [
  'select a from t where b = \'it\\\'s\' and c = "d\\"e" # note\n and f = 1',
  'select a, b, c, d, e from t # last',
];

function checkSql(text, kind) {
  const first = prettyOf(text, kind);
  assert.equal(first.changed, first.text !== text);
  assert.equal(strip(first.text), strip(text), `tokens kept: ${text}`);
  for (const k of keepers(text)) assert.ok(first.text.includes(k), `kept ${k} in ${text}`);
  const second = prettyOf(first.text, kind);
  assert.equal(second.text, first.text, `idempotent: ${text}`);
  assert.equal(second.changed, false);
  assert.equal(first.text.split('\n').filter((l) => l.endsWith(' ') && !/^\s*$/.test(l)).length, 0, 'no trailing space');
  return first;
}

test('SQL samples keep their tokens, strings, names and comments and format twice the same', () => {
  for (const text of SQL) for (const kind of ['pg', 'my', 'sqlt']) {
    // the escapes of mysql make a few samples differ, so only the safe properties are checked for them
    const first = prettyOf(text, kind);
    assert.equal(strip(first.text), strip(text));
    assert.equal(prettyOf(first.text, kind).text, first.text);
  }
  for (const text of SQL) checkSql(text, 'pg');
  for (const text of MY) checkSql(text, 'my');
});

test('a select with joins, where, group, order and limit has one clause per line', () => {
  assert.equal(
    fmt('SELECT a,b FROM t1 INNER JOIN t2 ON t1.id=t2.id LEFT OUTER JOIN t3 ON t3.id = t2.id AND t3.k = 1 WHERE t1.a > 1 AND (t1.b < 2 OR t1.c = 3) GROUP BY a HAVING count(*) > 1 AND sum(x) < 3 ORDER BY a DESC LIMIT 10 OFFSET 5'),
    ['SELECT a,b', 'FROM t1', 'INNER JOIN t2 ON t1.id=t2.id', 'LEFT OUTER JOIN t3 ON t3.id = t2.id', '  AND t3.k = 1', 'WHERE t1.a > 1', '  AND (t1.b < 2 OR t1.c = 3)', 'GROUP BY a', 'HAVING count(*) > 1', '  AND sum(x) < 3', 'ORDER BY a DESC', 'LIMIT 10', 'OFFSET 5'].join('\n'),
  );
});

test('a sub-query is indented one more level and its closing parenthesis has its own line', () => {
  assert.equal(
    fmt('select a from t where id in (select id from u where x = 1)'),
    ['select a', 'from t', 'where id in (', '  select id', '  from u', '  where x = 1', ')'].join('\n'),
  );
  assert.equal(
    fmt('select a from (select b from (select c from d) x) y'),
    ['select a', 'from (', '  select b', '  from (', '    select c', '    from d', '  ) x', ') y'].join('\n'),
  );
});

test('a CTE, a union and the other statements', () => {
  assert.equal(
    fmt('with a as (select 1), b as (select 2) select * from a union all select 2'),
    ['with a as (', '  select 1', '),', 'b as (', '  select 2', ')', 'select *', 'from a', 'union all', 'select 2'].join('\n'),
  );
  assert.equal(fmt("insert into t (a, b) values (1, 'x') returning id"), ["insert into t (a, b)", "values (1, 'x')", 'returning id'].join('\n'));
  assert.equal(fmt('update t set a = 1 where id = 3'), ['update t', 'set a = 1', 'where id = 3'].join('\n'));
  assert.equal(fmt('delete from t where a = 1'), ['delete from t', 'where a = 1'].join('\n'));
  assert.equal(fmt('select 1; select 2;'), ['select 1;', '', 'select 2;'].join('\n'));
});

test('a long select list is one item per line, a short one stays on the line', () => {
  assert.equal(fmt('select a, b, c from t'), 'select a, b, c\nfrom t');
  assert.equal(fmt('select a, b, c, d from t'), 'select\n  a,\n  b,\n  c,\n  d\nfrom t');
  assert.equal(fmt('select distinct a, b, c, d from t'), 'select distinct\n  a,\n  b,\n  c,\n  d\nfrom t');
  assert.equal(fmt('select distinct on (a, b) a, b, c, d from t'), 'select distinct on (a, b)\n  a,\n  b,\n  c,\n  d\nfrom t');
  assert.equal(fmt('select a, b, c, f(d, e) from t'), 'select\n  a,\n  b,\n  c,\n  f(d, e)\nfrom t');
  assert.equal(fmt('select aaaaaaaaaaaaaaaaaaaa, bbbbbbbbbbbbbbbbbbbbbbbb, ccccccccccccccccccccc from t'), 'select\n  aaaaaaaaaaaaaaaaaaaa,\n  bbbbbbbbbbbbbbbbbbbbbbbb,\n  ccccccccccccccccccccc\nfrom t');
  assert.equal(fmt('select a, b, c, d, from'), 'select\n  a,\n  b,\n  c,\n  d,\nfrom');
});

test('comments of both kinds keep their place and their text', () => {
  assert.equal(fmt('select a -- note\n, b from t'), 'select a -- note\n, b\nfrom t');
  assert.equal(fmt('select a, -- c1\n b, c, d, e from t'), 'select\n  a, -- c1\n  b,\n  c,\n  d,\n  e\nfrom t');
  assert.equal(fmt('select a, /* c1 */ b, c, d, e from t'), 'select\n  a, /* c1 */\n  b,\n  c,\n  d,\n  e\nfrom t');
  assert.equal(fmt('select a\n-- own\nfrom t'), 'select a\n-- own\nfrom t');
  assert.equal(fmt('select a /* x */ from t'), 'select a /* x */\nfrom t');
  assert.equal(fmt('select a from t where a = 1 -- tail  \n'), 'select a\nfrom t\nwhere a = 1 -- tail');
  assert.equal(fmt('select 1; -- after\nselect 2'), 'select 1; -- after\n\nselect 2');
  assert.equal(fmt('select 1;\n-- own\nselect 2'), 'select 1;\n\n-- own\nselect 2');
  assert.equal(fmt('select /* multi\n   line  */ 1'), 'select /* multi\n   line  */ 1');
  assert.equal(fmt('-- only'), '-- only');
  assert.equal(fmt('/* only */  '), '/* only */');
  assert.equal(fmt('/* a /* b */ c */ select 1', 'pg'), '/* a /* b */ c */\nselect 1');
  assert.equal(fmt('select 1 # x  \n from t', 'my'), 'select 1 # x\nfrom t');
  assert.equal(fmt('select a # x', 'pg'), 'select a # x');
});

test('strings, quoted names and dollar quotes hold keywords, semicolons and parentheses untouched', () => {
  const text = "select 'a;b (c) from  where', \"my  col\" , `back  tick`, $$ x;  y $$, $t$ a $$ b $t$, 'it''s  ok' from \"a  b\" where x = '  '";
  const out = fmt(text);
  for (const k of ["'a;b (c) from  where'", '"my  col"', '`back  tick`', '$$ x;  y $$', '$t$ a $$ b $t$', "'it''s  ok'", '"a  b"', "'  '"]) assert.ok(out.includes(k), k);
  assert.equal(strip(out), strip(text));
  assert.ok(out.includes('\nfrom "a  b"'));
  assert.equal(fmt("select  'a\n  b'  from t", 'sqlt'), "select 'a\n  b'\nfrom t");
  assert.equal(fmt('select $1, $2 from t where a = $1', 'pg'), 'select $1, $2\nfrom t\nwhere a = $1');
  assert.equal(fmt("select E'it\\'s  x'  from t", 'pg'), "select E'it\\'s  x'\nfrom t");
  assert.equal(fmt("select 'C:\\'  from t", 'pg'), "select 'C:\\'\nfrom t");
  assert.equal(fmt("select 'it\\'s  x'  from t", 'my'), "select 'it\\'s  x'\nfrom t");
  assert.equal(fmt('select 1e+5, 1.5E-3, 1x from t', 'pg'), 'select 1e+5, 1.5E-3, 1x\nfrom t');
});

test('what cannot be read comes back as run, with changed false', () => {
  for (const text of ["select 'open", 'select "open', 'select `open', 'select /* open', 'select $$ open', 'select $a$ open $b$', 'select \u2192 1', 'select \u{1F600}', 'select \u0000', "select 'a\\"]) {
    const r = prettyOf(text, 'pg');
    assert.deepEqual(r, { text, changed: false }, text);
  }
  assert.deepEqual(prettyOf("select 'a\\", 'my'), { text: "select 'a\\", changed: false });
  assert.deepEqual(prettyOf('', 'pg'), { text: '', changed: false });
  assert.deepEqual(prettyOf('   ', 'pg'), { text: '', changed: true });
  const big = `select ${'a'.repeat(200001)}`;
  assert.deepEqual(prettyOf(big, 'pg'), { text: big, changed: false });
  assert.deepEqual(prettyOf(big, 'http'), { text: big, changed: false });
  assert.deepEqual(prettyOf(null, 'pg'), { text: null, changed: false });
  assert.deepEqual(prettyOf(42, 'http'), { text: 42, changed: false });
  const odd = { toString() { throw new Error('no'); } };
  assert.deepEqual(prettyOf('select 1', odd), { text: 'select 1', changed: false });
});

test('kinds that hold no SQL and no JSON are not changed', () => {
  for (const kind of ['ssh', 'kube', 'rds', 'kfk', 'mq', 'cmd', 'loc', 'mcp', 'fwd', '--', '', undefined, 'sql']) {
    for (const text of ['select  a from t', '{"a":1}', 'GET /x {"a":1}']) assert.deepEqual(prettyOf(text, kind), { text, changed: false });
  }
  assert.equal(prettyOf('select  1', 'http').changed, false);
  assert.equal(prettyOf('{"a":1}', 'pg').text, '{"a":1}');
});

test('a text that is already pretty is not changed', () => {
  const text = 'select a\nfrom t\nwhere x = 1\n  and y = 2';
  assert.deepEqual(prettyOf(text, 'sqlt'), { text, changed: false });
});

test('a command of 27,000 characters is done fast and keeps its tokens', () => {
  const cases = [
    `select ${Array.from({ length: 3000 }, (_, i) => `cc${i}_n`).join(', ')} from t`,
    `select '${'x'.repeat(27000)}' from t where a = 1`,
    `select ${'a, '.repeat(9000)}b from t`,
    `select a from t where ${'x = 1 and '.repeat(2700)}y = 2`,
    `select ${'(select 1 from t) , '.repeat(1300)}1`,
    `select ${'('.repeat(13000)}1${')'.repeat(13000)}`,
    `${'select 1; '.repeat(2700)}`,
    `select a from t ${'-- note\n'.repeat(3500)}`,
    `select ${'select '.repeat(4000)}`,
    `select 1 from t ${'left join u on a = b '.repeat(1300)}`,
  ];
  for (const text of cases) {
    const started = Date.now();
    const r = prettyOf(text, 'pg');
    const took = Date.now() - started;
    assert.ok(took < 500, `took ${took} ms`);
    assert.ok(text.length >= 26000, `${text.slice(0, 30)} ${text.length}`);
    assert.equal(strip(r.text), strip(text));
    assert.equal(prettyOf(r.text, 'pg').text, r.text);
  }
  const list = prettyOf(cases[0], 'pg').text.split('\n');
  assert.equal(list.length, 3002);
  assert.equal(prettyOf(cases[1], 'my').text.includes('x'.repeat(27000)), true);
});

// JSON

test('JSON objects, arrays and nesting are laid out with two spaces', () => {
  assert.equal(prettyOf('{"a":1,"b":[1,2,{"c":null}],"d":{"e":true,"f":false}}', 'es').text,
    ['{', '  "a": 1,', '  "b": [', '    1,', '    2,', '    {', '      "c": null', '    }', '  ],', '  "d": {', '    "e": true,', '    "f": false', '  }', '}'].join('\n'));
  assert.equal(prettyOf('[1, 2]', 'mgo').text, '[\n  1,\n  2\n]');
  assert.equal(prettyOf('{ }', 'http').text, '{}');
  assert.equal(prettyOf('{"a":[ ],"b":{ }}', 'http').text, '{\n  "a": [],\n  "b": {}\n}');
  assert.equal(prettyOf('{"a":1}', 'es').changed, true);
  const pretty = '{\n  "a": 1\n}';
  assert.deepEqual(prettyOf(pretty, 'es'), { text: pretty, changed: false });
  assert.equal(prettyOf(prettyOf('{"a":[1,{"b":2}]}', 'es').text, 'es').changed, false);
});

test('numbers, strings and literals are copied byte for byte', () => {
  const text = '{"big":12345678901234567890,"exp":1e999,"neg":-0.0,"f":1.50E+2,"u":"\\u00e9\\ud83d\\ude00 \\"q\\" \\\\ \\/","dup":1,"dup":2,"1":"a","0":"b","s":"a  b : , } ]"}';
  const out = prettyOf(text, 'es').text;
  for (const part of ['12345678901234567890', '1e999', '-0.0', '1.50E+2', '"\\u00e9\\ud83d\\ude00 \\"q\\" \\\\ \\/"', '"dup": 1,', '"dup": 2', '"1": "a",\n  "0": "b"', '"a  b : , } ]"']) assert.ok(out.includes(part), part);
  assert.equal(strip(out), strip(text));
  assert.equal(JSON.stringify(JSON.parse(out)), JSON.stringify(JSON.parse(text)));
});

test('the text before and after the document stays as it is', () => {
  assert.equal(prettyOf('GET /x {"a":1}', 'http').text, 'GET /x {\n  "a": 1\n}');
  assert.equal(prettyOf('POST /idx/_search?x=1 {"q":{"match_all":{}}} (3 hits)', 'es').text, 'POST /idx/_search?x=1 {\n  "q": {\n    "match_all": {}\n  }\n} (3 hits)');
  assert.equal(prettyOf('find orders', 'mgo').text, 'find orders');
  assert.equal(prettyOf('{"find":"orders","filter":{"a":{"$gt":1}}}', 'mgo').text, '{\n  "find": "orders",\n  "filter": {\n    "a": {\n      "$gt": 1\n    }\n  }\n}');
  assert.equal(prettyOf('cmd {oops} {"a":1}', 'mgo').text, 'cmd {oops} {\n  "a": 1\n}');
  assert.equal(prettyOf('GET /x?ids=[1,2]', 'http').text, 'GET /x?ids=[1,2]');
  assert.equal(prettyOf('a{"b":1}}', 'http').text, 'a{"b":1}}');
});

test('text that is no JSON document is returned as run', () => {
  for (const text of ['', 'GET /x', '{', '[1,', '{"a":}', '{"a":1,}', "{'a':1}", '"str"', '123', '{"a":"b\nc"}', '{]', '[}', '{"a":1', '{"a":"\\', `GET /x ${'{'.repeat(50)}`, `${'[ '.repeat(100)}`]) {
    assert.deepEqual(prettyOf(text, 'http'), { text, changed: false }, text);
  }
  const many = `x ${'{} '.repeat(30)}{"a":1}`;
  assert.equal(prettyOf(many, 'es').text.includes('"a": 1'), false);
  assert.equal(prettyOf('{"a":"\\"}"}', 'es').text, '{\n  "a": "\\"}"\n}');
});

test('a document of 27,000 characters is done fast', () => {
  const doc = `{"rows":[${Array.from({ length: 1800 }, (_, i) => `{"id":${i},"v":"x"}`).join(',')}],"s":"${'y'.repeat(5000)}"}`;
  const started = Date.now();
  const r = prettyOf(doc, 'es');
  assert.ok(Date.now() - started < 500);
  assert.ok(doc.length > 27000);
  assert.equal(strip(r.text), strip(doc));
  assert.equal(prettyOf(r.text, 'es').text, r.text);
});

test('the JSON reader agrees with JSON.parse on generated documents', () => {
  let seed = 7;
  const rnd = (n) => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return seed % n;
  };
  const value = (d) => {
    const k = rnd(d > 3 ? 4 : 6);
    if (k === 0) return String(rnd(1000) - 500);
    if (k === 1) return ['true', 'false', 'null', '1e999', '12345678901234567890', '-0.5E-3'][rnd(6)];
    if (k === 2) return JSON.stringify(['a', 'b c', '\u00e9', '"', '\\', '{[,:]}', ''][rnd(7)]);
    if (k === 3) return JSON.stringify('x\\u00e9y');
    if (k === 4) return `[${Array.from({ length: rnd(4) }, () => value(d + 1)).join(rnd(2) ? ',' : ' , ')}]`;
    return `{${Array.from({ length: rnd(4) }, () => `"k${rnd(3)}"${rnd(2) ? ':' : ' : '}${value(d + 1)}`).join(',')}}`;
  };
  for (let n = 0; n < 500; n += 1) {
    const text = `${rnd(2) ? 'GET /p ' : ''}${[`{"a":${value(0)}}`, `[${value(0)}]`][rnd(2)]}${rnd(2) ? ' tail' : ''}`;
    const r = prettyOf(text, 'es');
    assert.equal(strip(r.text), strip(text));
    assert.equal(prettyOf(r.text, 'es').text, r.text);
  }
});

// Fuzz

test('2,000 generated strings never throw and keep their tokens or come back as run', () => {
  let seed = 12345;
  const rnd = (n) => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return Math.floor(seed / 65536) % n;
  };
  const PIECES = ['select', 'SELECT', 'from', 'where', 'and', 'or', 'join', 'left', 'outer', 'inner', 'on', 'group', 'by', 'order', 'having', 'limit', 'offset', 'union', 'all', 'with', 'as', 'insert', 'into', 'values', 'update', 'set', 'delete', 'returning', 'between', 'case', 'when', 'end', 'distinct', 'natural', 'lateral', 'a', 'b1', 'c_d', 't.x', '1', '2.5e3', '$1', ',', ';', '(', ')', '(', ')', '*', '=', '.', "'", "''", '"', '`', '$$', '$t$', '--', '/*', '*/', '#', '\\', 'E', 'e', '\u00e9', '\u65e5', '\u2192', '\u{1F600}', ' ', ' ', ' ', '\n', '\t', '\r\n', "'x y'", '"q r"', '-- c\n', '/* c */'];
  const KINDS = ['pg', 'my', 'sqlt', 'es', 'ssh'];
  let changed = 0;
  for (let n = 0; n < 2500; n += 1) {
    const length = 1 + rnd(40);
    let text = '';
    for (let i = 0; i < length; i += 1) text += PIECES[rnd(PIECES.length)] + (rnd(3) === 0 ? '' : ' ');
    const kind = KINDS[rnd(KINDS.length)];
    const r = prettyOf(text, kind);
    assert.equal(typeof r.text, 'string');
    assert.equal(r.changed, r.text !== text);
    assert.ok(r.text === text || strip(r.text) === strip(text), `tokens kept: ${JSON.stringify(text)}`);
    if (r.changed) changed += 1;
    if (kind === 'pg' || kind === 'my' || kind === 'sqlt') assert.equal(prettyOf(r.text, kind).text, r.text, `idempotent: ${JSON.stringify(text)}`);
  }
  assert.ok(changed > 300, `${changed}`);
});
