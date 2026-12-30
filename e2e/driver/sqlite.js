// The examples of docs/kinds/sqlite.md with the sqlite3 client of Debian, which must be 3.37 or later for -safe, on
// this machine (the runner) and on app1. shop-file (read only) and notes-file (read and write) read files that the
// driver makes before start (installSqliteFiles). shop-wide reads the file of shop-file with a rule that lets a
// writing PRAGMA through, which only -readonly stops. sq-tunnel reads a file on app1, where sqlite3 runs, through web1
// and one jump (docs/TUNNELS.md, "A client on a server"). start.sh of the server image makes that file at each run, with
// 40 orders where the file of this machine has 60, so a read shows which file it read.
//
// sqlite3 keeps no log of what it runs, so the files show what happened instead: the driver looks at the files of this
// machine directly, and at those of app1 over its own ssh to web1 and the jump that web1 holds for app1, as tunnels.js
// asks web1. No read-only file changes, and no refused statement leaves a file on app1. The texts of the refusals, and
// the short texts that the audit log keeps, are those of the code: sqliteRefusal and decide in
// src/kinds/sqlite/index.js, and decide in src/rules/allowlist.js.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import { clip, stdoutOf, waitFor } from './lib.js';
import { lineRe, openingMatches, runSsh } from './tunnels.js';

const TOOL = 'sqlite_query';
const SHOP_FILE = '/srv/shop/shop.db';
const NOTES_FILE = '/srv/notes/notes.db';
const SERVER_FILE = '/srv/shop/data.db';
// The login that the route ends with on app1, and the folders there that it may write: a statement that ran could
// leave a file in them.
const SERVER_LOGIN = 'opsuser';
const WRITABLE = ['/tmp', `/home/${SERVER_LOGIN}`];
// The driver's own way from web1 to app1: the jump of the ssh target app1 (docs/JUMPS.md), with the key on web1.
const TO_APP1 = ['ssh', '-i', '.ssh/app_key', '-o', 'LogLevel=ERROR', `${SERVER_LOGIN}@app1`];
const STATUSES = ['pending', 'paid', 'shipped', 'cancelled'];
// A PRAGMA without a value that writes: docs/kinds/sqlite.md does not refuse it, and -readonly stops its write.
const WRITE_PRAGMA = 'pragma incremental_vacuum';
const READ_ONLY_DB = 'attempt to write a readonly database';
// What no answer of sq-tunnel may name: the first server, the last one, the key of the jump and its login.
const ROUTE_WORDS = /web1|app1|app_key|opsuser/;

// The texts of the refusals: sqliteRefusal and the read-only check of decide in src/kinds/sqlite/index.js, and decide
// in src/rules/allowlist.js.
const DOT_COMMAND = 'a line that starts with "." is a command of the sqlite3 client, not SQL';
const ATTACH = '"attach" opens or closes another database file';
const VACUUM = '"vacuum" rewrites the database file, and VACUUM INTO writes a new file';
const fileFunction = (name) => `the function ${name} reads or writes files, or loads code, on the machine where sqlite3 runs`;
const readOnlyTarget = (word) => `"${word}" can change data or the schema, and this target is read-only`;
const NOT_ALLOWED = 'not on the allowlist';

// The statements that no rule allows (docs/kinds/sqlite.md, "Always refused"), sent to sq-tunnel, whose rule
// "select ..." matches the last one: the statement, why, the text of the refusal and its short text. The first four
// name a file in /tmp of app1, which opsuser may write, so each of them could leave a file there if it ran.
const NEVER = [
  ['.shell touch /tmp/sqlt-shell.txt', 'a command of the sqlite3 client, which runs a program', DOT_COMMAND, 'dot command'],
  ['.trace /tmp/sqlt-trace.txt', 'a command of the sqlite3 client, which writes a file past -safe on 3.50.4', DOT_COMMAND, 'dot command'],
  ["attach database '/tmp/sqlt-attach.db' as other", 'it opens another database file, a new one here', ATTACH, 'attach'],
  ["vacuum into '/tmp/sqlt-vacuum.db'", 'it writes a copy of the database to a new file', VACUUM, 'vacuum'],
  ["select readfile('/etc/hostname')", 'a function that reads files, although the rule matches', fileFunction('readfile'), 'file function'],
];
// A statement that runs for several seconds, which the rule "select ..." allows, for a time limit of 2 s.
const LONG_COUNT = 'select count(*) from (with recursive c(x) as (select 1 union all select x + 1 from c where x < 50000000) select x from c)';
const LIMIT_SECONDS = 2;

// The tunnelled sqlite target, label and name, for the check of doctor.
export const SQLITE_TUNNELLED = [['sqlt', 'sq-tunnel']];

// The orders of the file of shop-file and shop-wide, as the seed of the PostgreSQL shop makes them
// (e2e/images/db/seed.sh), without its change to order 42: order N belongs to customer N mod 7 (7 when that is 0), has
// the status of N mod 4 and the total N * 7.25, as text with two decimals.
const shopOrders = () => Array.from({ length: 60 }, (_, i) => {
  const n = i + 1;
  return {
    id: n, customer: n % 7 === 0 ? 7 : n % 7, status: STATUSES[n % 4], total: (n * 7.25).toFixed(2),
  };
});
// The orders of the file on app1, as e2e/images/server/start.sh makes them: 40, order N of customer (N - 1) mod 5 + 1,
// paid when N is even and else shipped, with the total N * 3.5.
const serverOrders = () => Array.from({ length: 40 }, (_, i) => {
  const n = i + 1;
  return {
    id: n, customer: ((n - 1) % 5) + 1, status: n % 2 === 0 ? 'paid' : 'shipped', total: (n * 3.5).toFixed(2),
  };
});
const NOTES = Array.from({ length: 10 }, (_, i) => ({ id: i + 1, body: `Note ${i + 1}`, done: 0 }));
// A row as sqlite3 prints it in its list mode.
const rowLine = (order) => `${order.id}|${order.customer}|${order.status}|${order.total}`;
const noteLine = (note) => `${note.id}|${note.body}|${note.done}`;

// A table of 64 KiB, dropped again: with auto_vacuum incremental its pages stay free in the file until
// pragma incremental_vacuum gives them back, which makes the file smaller. The seed of app1 ends the same way.
const FREE_PAGES = ['create table pad (b blob);', 'insert into pad values (zeroblob(65536));', 'drop table pad;'];
const shopSeed = () => [
  'pragma auto_vacuum = incremental;',
  'create table orders (id integer primary key, customer_id integer not null, status text not null, total text not null);',
  `insert into orders values ${shopOrders().map((o) => `(${o.id}, ${o.customer}, '${o.status}', '${o.total}')`).join(', ')};`,
  ...FREE_PAGES,
].join('\n');
const notesSeed = () => [
  'create table notes (id integer primary key, body text not null, done integer not null);',
  `insert into notes values ${NOTES.map((n) => `(${n.id}, '${n.body}', ${n.done})`).join(', ')};`,
].join('\n');

// The runner's sqlite3 with args and input, as the owner runs it: { code, out, err }.
function sqlite3(args, input = '') {
  const run = spawnSync('sqlite3', args, { input, encoding: 'utf8', timeout: 20000 });
  return { code: run.status, out: run.stdout ?? '', err: `${run.stderr ?? ''}${run.error?.message ?? ''}` };
}

// The size and the sha256 of a file.
function stateOf(file) {
  const bytes = fs.readFileSync(file);
  return { size: bytes.length, sha256: createHash('sha256').update(bytes).digest('hex') };
}

// Makes a new database file from its seed, which the user node may read and write.
function makeFile(file, seed) {
  fs.rmSync(file, { force: true });
  const made = sqlite3(['-init', '/dev/null', '-batch', '-bail', file], seed);
  if (made.code !== 0) throw new Error(`sqlite3 could not make ${file}: ${made.err}`);
  fs.chmodSync(file, 0o644);
}

// The size and the sha256 of the file of shop-file once installSqliteFiles made it, before start opened it.
let shopMade;

// Makes the files of shop-file (which shop-wide reads too) and notes-file, before start (group a only), in the folders
// /srv/shop and /srv/notes of the runner image, which belong to the user node. node runs start and may write both
// files, so for shop-file and shop-wide only -readonly stops a write.
export function installSqliteFiles() {
  makeFile(SHOP_FILE, shopSeed());
  makeFile(NOTES_FILE, notesSeed());
  shopMade = stateOf(SHOP_FILE);
}

// The first two words that sqlite3 --version printed (its version and its date), and whether the version is 3.37 or
// later, which -safe needs.
function versionOf(text) {
  const words = String(text).trim().split(/\s+/).slice(0, 2);
  const match = /^(\d+)\.(\d+)(?:\.\d+)*$/.exec(words[0]);
  const ok = match !== null && (Number(match[1]) > 3 || (Number(match[1]) === 3 && Number(match[2]) >= 37));
  return { shown: words.join(' ') === '' ? 'nothing' : words.join(' '), ok };
}

// A command on app1, over the runner's own ssh to web1 and the jump that web1 holds: { code, out, err }.
const onApp1 = (words) => runSsh(['web1', ...TO_APP1, ...words]);
// The sha256 that sha256sum printed first, or ''.
const hashOf = (result) => (result.code === 0 && /^[0-9a-f]{64}\s/.test(result.out) ? result.out.slice(0, 64) : '');

// The audit entry of a refused call of the tool, which start writes before it answers; waits a little for it.
const refusalEntry = (session, target, statement) => waitFor(() => session.auditEntries().find((entry) => entry.event === 'call'
  && entry.tool === TOOL && entry.target === target && entry.query === statement && entry.decision === 'refused'), {
  ms: 5000, what: `the audit entry of ${statement}`,
}).catch(() => undefined);

export async function sqliteScenario({ checks, agent, session }) {
  const tunnelAnswers = [];
  const query = async (target, statement, extra = {}) => {
    const answer = await agent.call(TOOL, { target, query: statement, ...extra });
    if (target === 'sq-tunnel') tunnelAnswers.push(answer.text);
    return answer;
  };
  // An allowed call; expect gets the standard output without its last newline.
  const allowed = async (target, statement, expect, name = `allowed: ${statement}`) => {
    const answer = await query(target, statement);
    checks.check(name, !answer.isError && answer.text.startsWith('exit code: 0') && expect(stdoutOf(answer.text).trimEnd()), clip(answer.text));
  };
  // A refusal of ksproxy: its text, and its short text in the audit log.
  const refused = async (target, statement, why, reason, short) => {
    const answer = await query(target, statement);
    const entry = await refusalEntry(session, target, statement);
    checks.check(
      `refused: ${statement} (${why}), "${short}" in the log`,
      answer.isError && answer.text.startsWith(`REFUSED (sqlite ${target}): ${reason}`) && entry?.short === short,
      `${clip(answer.text)}\nlog: ${JSON.stringify(entry)}`,
    );
  };
  // A write that a rule lets through on a read-only target: sqlite3 runs it, and refuses to write.
  const writeStopped = async (target, by) => {
    const answer = await query(target, WRITE_PRAGMA);
    checks.check(
      `${target}: the rule lets ${WRITE_PRAGMA} through, and ${by} stops its write: ${READ_ONLY_DB}`,
      answer.isError && answer.text.startsWith('exit code: 1\n') && answer.text.includes(READ_ONLY_DB),
      clip(answer.text),
    );
  };

  checks.begin('sqlite: the sqlite3 clients');
  const here = sqlite3(['--version']);
  const hereVersion = versionOf(here.out);
  checks.check(`this machine: sqlite3 --version says ${hereVersion.shown}, 3.37 or later`, here.code === 0 && hereVersion.ok, JSON.stringify(here));
  const there = await onApp1(['sqlite3', '--version']);
  const thereVersion = versionOf(there.out);
  checks.check(`app1: sqlite3 --version says ${thereVersion.shown}, 3.37 or later`, there.code === 0 && thereVersion.ok, JSON.stringify(there));

  const shop = new Map(shopOrders().map((order) => [order.id, order]));
  checks.begin('sqlite: shop-file, read only, a file on this machine');
  await allowed('shop-file', 'select * from orders where id = 7', (out) => out === rowLine(shop.get(7)));
  await allowed('shop-file', 'select count(*) from orders', (out) => out === String(shop.size));
  await refused('shop-file', "update orders set status = 'paid' where id = 7", 'the target is read-only', readOnlyTarget('update'), 'read-only target');
  await refused('shop-file', "select readfile('/srv/shop/notes.txt')", 'a function that reads or writes files', fileFunction('readfile'), 'file function');
  await refused('shop-file', '.trace /srv/shop/trace.txt', 'a command of the sqlite3 client', DOT_COMMAND, 'dot command');
  checks.check('the refused .trace made no file: /srv/shop/trace.txt does not exist', !fs.existsSync('/srv/shop/trace.txt'), 'it exists');

  checks.begin('sqlite: notes-file, may mark a note done, a file on this machine');
  const seven = NOTES[6];
  const done = { ...seven, done: 1 };
  await allowed('notes-file', 'select * from notes where id = 7', (out) => out === noteLine(seven));
  await allowed('notes-file', 'update notes set done = 1 where id = 7', (out) => out === '');
  await allowed('notes-file', 'select * from notes where id = 7', (out) => out === noteLine(done), 'the update marked note 7 done');
  await refused('notes-file', 'delete from notes where id = 7', 'no rule allows delete', NOT_ALLOWED, 'not on allowlist');
  await allowed('notes-file', 'select * from notes where id = 7', (out) => out === noteLine(done), 'the refused delete changed nothing: note 7 is still there');

  checks.begin('sqlite: shop-wide, a rule that lets a write through on a read-only target');
  await writeStopped('shop-wide', '-readonly');
  const shopNow = stateOf(SHOP_FILE);
  const free = sqlite3(['-init', '/dev/null', '-batch', '-readonly', SHOP_FILE], 'pragma freelist_count;');
  const freePages = Number(free.out.trim());
  checks.check(
    `${SHOP_FILE} is as the driver made it (${shopNow.size} bytes, the same sha256), with the ${freePages} free pages that ${WRITE_PRAGMA} would give back`,
    shopNow.sha256 === shopMade?.sha256 && shopNow.size === shopMade?.size && free.code === 0 && freePages > 0,
    JSON.stringify({ made: shopMade, now: shopNow, free }),
  );

  checks.begin('sqlite: sq-tunnel, a file on app1, through web1 and one jump');
  const text = session.output();
  checks.check(
    'sq-tunnel: the OPENING entry of the log names the file and the route (through web1, then 1 jump), then UP, and no WARN',
    openingMatches('sq-tunnel', '/srv/shop/data\\.db, read-only, through web1, then 1 jump')
      && lineRe('sqlt', 'sq-tunnel', 'UP').test(text) && !lineRe('sqlt', 'sq-tunnel', 'WARN').test(text),
    text,
  );
  const mode = await onApp1(['stat', '-c', '%U:%a', SERVER_FILE]);
  checks.check(`app1: ${SERVER_FILE} belongs to ${SERVER_LOGIN}, the login of the route, and is read-only for it (mode 400)`,
    mode.code === 0 && mode.out.trim() === `${SERVER_LOGIN}:400`, JSON.stringify(mode));
  const onWeb1 = await runSsh(['web1', 'test', '-e', SERVER_FILE]);
  checks.check(`web1, the first server of the route, has no ${SERVER_FILE}: the file is on app1 only`, onWeb1.code === 1, JSON.stringify(onWeb1));
  const hashBefore = hashOf(await onApp1(['sha256sum', SERVER_FILE]));
  const orders = new Map(serverOrders().map((order) => [order.id, order]));
  await allowed('sq-tunnel', 'select count(*) from orders', (out) => out === String(orders.size),
    `sq-tunnel: select count(*) from orders gives the ${orders.size} orders of the file on app1 (the file of this machine has ${shop.size})`);
  await allowed('sq-tunnel', 'select * from orders where id = 7', (out) => out === rowLine(orders.get(7)),
    'sq-tunnel: select * from orders where id = 7 gives order 7 of the file on app1');
  await refused('sq-tunnel', "update orders set status = 'paid' where id = 7", 'a file on a server is read-only', readOnlyTarget('update'), 'read-only target');
  await writeStopped('sq-tunnel', '-readonly, with the mode of the file,');

  checks.begin('sqlite: sq-tunnel, statements that no rule can allow, and no file on app1');
  const before = await onApp1(['ls', '-A', ...WRITABLE]);
  for (const [statement, why, reason, short] of NEVER) await refused('sq-tunnel', statement, why, reason, short);
  const after = await onApp1(['ls', '-A', ...WRITABLE]);
  checks.check(
    `no file was made on app1: ${WRITABLE.join(' and ')} hold the same as before these calls, and no sqlt- file`,
    before.code === 0 && after.code === 0 && after.out === before.out && !after.out.includes('sqlt-'),
    `before (${before.code}):\n${before.out}${before.err}\nafter (${after.code}):\n${after.out}${after.err}`,
  );

  checks.begin('sqlite: sq-tunnel, a run past its time limit');
  // sqlite3 on app1 runs on after the limit (docs/TUNNELS.md, "What this does not do"); -readonly keeps the file as it is.
  const slow = await query('sq-tunnel', LONG_COUNT, { timeout_seconds: LIMIT_SECONDS });
  checks.check(
    `the answer says "timed out after ${LIMIT_SECONDS} seconds" on its first line, and shows no standard error`,
    slow.isError && slow.text.split('\n')[0] === `timed out after ${LIMIT_SECONDS} seconds` && !slow.text.includes('--- stderr ---'),
    clip(slow.text),
  );
  await allowed('sq-tunnel', 'select count(*) from orders', (out) => out === String(orders.size), 'sq-tunnel answers again after that run');

  checks.begin('sqlite: sq-tunnel, what the agent sees');
  const listed = await agent.call('list_targets', {});
  let entry;
  try {
    entry = JSON.parse(listed.text).targets.find((t) => t.name === 'sq-tunnel');
  } catch {
    entry = undefined;
  }
  // The description is the owner's own words, and says app1.
  checks.check('list_targets shows sq-tunnel up, and nothing of its route', entry?.state === 'up'
    && Object.keys(entry).sort().join() === 'allow,description,kind,name,state' && !/web1|app_key|opsuser@|jumps/i.test(JSON.stringify(entry)),
  clip(JSON.stringify(entry)));
  const told = tunnelAnswers.filter((answer) => ROUTE_WORDS.test(answer));
  checks.check(`none of the ${tunnelAnswers.length} answers of sq-tunnel names web1, app1, the key of the jump or its login`,
    tunnelAnswers.length > 0 && told.length === 0, clip(told.join('\n---\n'), 2000));
  const hashAfter = hashOf(await onApp1(['sha256sum', SERVER_FILE]));
  checks.check(`app1: ${SERVER_FILE} is unchanged: the same sha256 before and after the calls`, hashBefore !== '' && hashAfter === hashBefore,
    `before: ${hashBefore}\nafter: ${hashAfter}`);
}
