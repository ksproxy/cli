import test from 'node:test';
import assert from 'node:assert/strict';
import { validateInventory } from '../src/inventory/inventory.js';
import mssql from '../src/kinds/mssql/index.js';
import { readStatement } from '../src/kinds/engines/sql.js';
import { TSQL } from './fixtures/sql-tsql.js';
import { tempDir } from './temp.js';

// The texts of test/fixtures/sql-tsql.js marked SERVER, run by a real SQL Server through sqlcmd, so that a person can
// compare how the server cuts each one with the words of the reader. It runs only with KSPROXY_TEST_MSSQL=HOST:PORT
// (and KSPROXY_TEST_MSSQL_PASSWORD, the password of agent_test, who owns the database shop with a table dbo.t);
// group m of scripts/e2e.sh runs it. It checks what a program can tell: no text drops the table unless the reader sees a drop in it.

const address = process.env.KSPROXY_TEST_MSSQL;
const skip = address === undefined ? 'needs a SQL Server: KSPROXY_TEST_MSSQL=HOST:PORT' : false;

function world() {
  const [host, port] = address.split(':');
  const root = tempDir('ksproxy-mssql-server-');
  const env = {
    PATH: process.env.PATH, HOME: root, TMPDIR: root, KSPROXY_STATE_DIR: `${root}/state`,
  };
  const target = validateInventory({
    mssql: [{
      name: 'server', host, port: Number(port), database: 'shop', user: 'agent_test', passwordEnv: 'P_PASSWORD', tls: 'require', readOnly: false, allow: ['...'],
    }],
  }).mssql[0];
  const run = (statement) => mssql.perform({ ...target, program: process.env.KSPROXY_SQLCMD ?? 'sqlcmd' }, { allowed: true }, {
    env, secrets: { P_PASSWORD: process.env.KSPROXY_TEST_MSSQL_PASSWORD }, timeoutMs: 30000, maxBytes: 65536, signal: new AbortController().signal, input: statement, opened: {},
  });
  return run;
}

const readerSays = (statement) => {
  try {
    return JSON.stringify(readStatement(statement, 'tsql'));
  } catch (err) {
    return `refused: ${err.short}`;
  }
};

test('the SERVER texts of the tsql fixture, on a real server', { skip, timeout: 600000 }, async (t) => {
  const run = world();
  const there = async () => /^1\b/m.test((await run("select count(*) from sys.tables where name = 't'")).stdout);
  assert.equal(await there(), true, 'the table dbo.t is there before the texts');
  const dropped = [];
  for (const [statement, , mark] of TSQL) {
    if (mark === undefined) continue;
    const result = await run(statement);
    t.diagnostic(`text ${JSON.stringify(statement)}\n  reader: ${readerSays(statement)}\n  server: exit ${result.exitCode}, ${JSON.stringify(result.stdout)}`);
    if (await there()) continue;
    // A text in which the reader sees the word that drops, which a read-only target refuses, may drop the table.
    if (!readStatement(statement, 'tsql').includes('drop')) dropped.push(statement);
    await run('create table dbo.t (a int)');
  }
  assert.deepEqual(dropped, [], 'texts that dropped dbo.t, though the reader sees no drop in them');
});
