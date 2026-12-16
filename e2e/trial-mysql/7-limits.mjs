// Point 7: the limits. The output limit in the middle of a row, the time limit in select sleep(60), a server that stops
// in the middle of an answer, a packet over 16 MiB, and the 1000 rows of sql_select_limit. At the end the two servers
// with the expired certificate, which it kills, are started again.
import {
  docker, helper, program, report, request, rootSql, SERVERS, waitReady,
} from './lib.mjs';

const rows = [];
const add = (label, server, r, extra = {}) => rows.push({
  label,
  server,
  exit: r.exitCode,
  timedOut: r.timedOut,
  truncated: r.truncated,
  ms: r.ms,
  outLength: r.stdout.length,
  outHead: r.stdout.slice(0, 80),
  outTail: r.stdout.slice(-60),
  err: r.stderr.trim().slice(0, 200),
  ...extra,
});
const sleeping = "select id from information_schema.processlist where info like 'select sleep(60)%'";

for (const fam of ['my', 'ma']) {
  const srv = `tr-${fam}`;
  const family = fam === 'ma' ? 'mariadb' : 'mysql';
  // The output limit in the middle of a row of 1 MB, and over many rows.
  let r = await helper(request(srv, { statement: 'select v from longtext_t' }), { maxBytes: 1000, withMax: true });
  add('output limit 1000 in the middle of a row of 1 MB', srv, r);
  r = await helper(request(srv, { statement: "select n, repeat('x', 100) from seq" }), { maxBytes: 5000, withMax: true });
  add('output limit 5000 over many rows', srv, r);
  // The time limit of 3 s in select sleep(60); then whether the server still runs it. The same with the program.
  r = await helper(request(srv, { statement: 'select sleep(60)' }), { timeoutMs: 3000 });
  add('time limit 3 s in select sleep(60)', srv, r, { stillOnServer: (await rootSql(srv, sleeping)).stdout.trim().split('\n').filter(Boolean).length });
  const p = await program(family, srv, 'select sleep(60)', { timeoutMs: 3000 });
  rows.push({
    label: 'the program stopped at 3 s in select sleep(60)', server: srv, exit: p.exitCode,
    stillOnServer: (await rootSql(srv, sleeping)).stdout.trim().split('\n').filter(Boolean).length,
  });
  for (const id of (await rootSql(srv, sleeping)).stdout.trim().split('\n').filter(Boolean)) await rootSql(srv, `KILL ${id}`);
  // A server that stops in the middle of an answer: KILL of the connection from another session while rows come.
  const pending = helper(request(srv, { statement: "select n, sleep(0.002), repeat('y', 500) from seq" }), { timeoutMs: 30000 });
  await new Promise((resolve) => { setTimeout(resolve, 1500); });
  const ids = await rootSql(srv, "select id from information_schema.processlist where info like 'select n, sleep(0.002)%'");
  for (const id of ids.stdout.trim().split('\n').filter(Boolean)) await rootSql(srv, `KILL ${id}`);
  r = await pending;
  add('KILL of the connection in the middle of the rows', srv, r, { lines: r.stdout.split('\n').length - 1 });
  // A value of 17 MB (over 16 MiB), one just under 16 MiB, and a statement of 17 MB.
  r = await helper(request(srv, { statement: "select repeat('a', 17000000)" }));
  add('a row of 17 MB (over 16 MiB)', srv, r);
  const p17 = await program(family, srv, "select repeat('a', 17000000)");
  rows.push({ label: 'the program: a row of 17 MB', server: srv, exit: p17.exitCode, err: p17.stderr.trim().slice(0, 200), outLength: p17.stdout.length });
  r = await helper(request(srv, { statement: "select repeat('b', 16777200)" }));
  add('a row just under 16 MiB', srv, r);
  r = await helper(request(srv, { statement: `select '${'c'.repeat(17000000)}' as big` }), { maxBytes: 1024 });
  add('a statement of 17 MB', srv, r);
  // The 1000 rows of sql_select_limit.
  r = await helper(request(srv, { statement: 'select n from seq' }));
  add('1000 rows of sql_select_limit', srv, r, { lines: r.stdout.split('\n').length - 2 });
}

// A server that stops in the middle of the rows: its container killed.
for (const srv of ['tr-my-exp', 'tr-ma-exp'].filter((s) => SERVERS[s])) {
  const pending = helper(request(srv, { statement: "select n, sleep(0.002), repeat('z', 500) from seq" }), { timeoutMs: 30000 });
  await new Promise((resolve) => { setTimeout(resolve, 1500); });
  await docker(['kill', srv]);
  const r = await pending;
  add('the container of the server killed in the middle of the rows', srv, r, { lines: r.stdout.split('\n').length - 1 });
  await docker(['start', srv]);
  await waitReady(srv);
}

report(rows);
