// Points 3, 4 and 5: the read-only session, one statement only, and requests for a file of this machine.
import {
  docker, helper, listen, net, packet, report, request, rootSql, SERVERS,
} from './lib.mjs';

const rows = [];
async function one(label, server, fields) {
  const r = await helper(request(server, fields));
  rows.push({
    label, server, exit: r.exitCode, out: r.stdout.trim().slice(0, 160), err: r.stderr.trim().slice(0, 220),
  });
  return r;
}

const WRITES = [
  "insert into w values (10, 'ten')",
  "update w set v = 'x' where id = 1",
  'delete from w where id = 1',
  "replace into w values (1, 'uno')",
  'create table made_ro (id int)',
  'create temporary table tmp_ro (id int)',
  'create database made_ro_db',
  'create view made_view as select 1',
  'drop table victim',
  'truncate table victim',
  'alter table w add column extra int',
  'rename table victim to victim2',
  'create index ix_v on w (v)',
  'analyze table w',
  'optimize table w',
  "select * from w into outfile '/tmp/ro-out.txt'",
  "select * from w into dumpfile '/tmp/ro-dump.txt'",
  'set session transaction read write',
  'start transaction read write',
  'set session transaction_read_only = 0',
  'call two_results()',
  'call sneaky()',
  'lock tables w write',
  "grant select on trial.w to 'empty_user'@'%'",
  'create user made_user',
  "do get_lock('ro_lock', 0)",
  'flush tables',
  "load data infile '/tmp/ro-out.txt' into table w",
];

for (const fam of ['my', 'ma']) {
  const srv = `tr-${fam}`;
  // What a run before left: the files of INTO OUTFILE and the row of the procedure sneaky.
  await docker(['exec', srv, 'rm', '-f', '/tmp/ro-out.txt', '/tmp/ro-dump.txt']);
  await rootSql(srv, 'delete from trial.w where id >= 10');
  // Point 3: each statement in the read-only session, by a user with every right on the database and by one that also
  // has FILE.
  for (const user of ['native_user', 'file_user']) {
    for (const statement of WRITES) await one(`read-only ${user}: ${statement}`, srv, { user, statement });
  }
  const check = await rootSql(srv, `select (select count(*) from trial.w), (select count(*) from trial.w where id = 99),
    (select count(*) from trial.victim), (select count(*) from information_schema.tables where table_schema = 'trial'),
    (select count(*) from mysql.user where user = 'made_user'),
    (select count(*) from information_schema.schemata where schema_name = 'made_ro_db')`);
  const files = await docker(['exec', srv, 'sh', '-c', 'ls /tmp/ro-* 2>&1']);
  rows.push({
    label: 'after the read-only calls: rows of w, rows of w by sneaky, rows of victim, tables, made_user, made_ro_db; files',
    server: srv,
    out: check.stdout.trim(),
    err: files.stdout.trim(),
  });
  await rootSql(srv, 'delete from trial.w where id >= 10');
  // The session decides: the same insert with readOnly false passes.
  await one('read-write: insert', srv, { user: 'native_user', readOnly: false, statement: "insert into w values (10, 'ten')" });
  await one('read-write: delete it again', srv, { user: 'native_user', readOnly: false, statement: 'delete from w where id = 10' });

  // Point 4: one statement only, also in a read-write session.
  for (const statement of ['select 1; drop table victim', 'select 1;drop table victim;', 'select 1 ; select 2', 'select 1;',
    'select 1;  ', 'select 1 -- c', 'select 1 # c', 'select 1 /* c */', 'select 1 /*!50000 ; drop table victim */']) {
    await one(`one statement: ${JSON.stringify(statement)}`, srv, { user: 'native_user', readOnly: false, statement });
  }
  const victim = await rootSql(srv, 'select count(*) from trial.victim');
  rows.push({ label: 'rows of victim after point 4', server: srv, out: victim.stdout.trim(), err: victim.stderr.trim() });

  // Point 5: LOAD DATA LOCAL against an honest server.
  await one('load data local infile, honest server, read-only', srv, { statement: "load data local infile '/etc/passwd' into table loadt" });
  await one('load data local infile, honest server, read-write', srv, {
    readOnly: false, statement: "load data local infile '/etc/passwd' into table loadt",
  });
  const loaded = await rootSql(srv, 'select count(*) from trial.loadt');
  rows.push({ label: 'rows of loadt after LOCAL', server: srv, out: loaded.stdout.trim() });
}

// Point 5: a stand-in that relays to the real server (without TLS) and answers one statement by itself with a request
// for a file. It records every byte the client sends after that request.
async function relay(realHost, trigger) {
  const record = { afterRequest: [], asked: false };
  const server = await listen((client) => {
    client.on('error', () => {});
    const up = net.connect({ host: realHost, port: 3306 });
    up.on('error', () => {});
    up.on('data', (c) => { if (!record.asked) client.write(c); });
    up.on('end', () => client.end());
    let buf = Buffer.alloc(0);
    client.on('data', (c) => {
      if (record.asked) {
        record.afterRequest.push(Buffer.from(c));
        return;
      }
      buf = Buffer.concat([buf, c]);
      while (buf.length >= 4 && buf.length >= 4 + buf.readUIntLE(0, 3)) {
        const whole = buf.subarray(0, 4 + buf.readUIntLE(0, 3));
        buf = buf.subarray(whole.length);
        const payload = whole.subarray(4);
        if (payload[0] === 0x03 && payload.subarray(1).toString('utf8') === trigger) {
          record.asked = true;
          client.write(packet(1, Buffer.concat([Buffer.from([0xfb]), Buffer.from('/etc/passwd')])));
          setTimeout(() => { client.end(); up.destroy(); }, 1000);
          return;
        }
        up.write(whole);
      }
    });
  });
  return { server, record, port: server.address().port };
}

for (const fam of ['my', 'ma']) {
  for (const statement of ['select 1', "load data local infile '/etc/passwd' into table loadt"]) {
    const s = await relay(SERVERS[`tr-${fam}-notls`], statement);
    const r = await helper({
      ...request(`tr-${fam}-notls`, { statement, readOnly: false }), host: '127.0.0.1', port: s.port,
    });
    await new Promise((resolve) => { setTimeout(resolve, 1200); });
    const sent = Buffer.concat(s.record.afterRequest);
    rows.push({
      label: `a stand-in asks for /etc/passwd after ${JSON.stringify(statement)}`,
      server: `tr-${fam}-notls`,
      exit: r.exitCode,
      out: r.stdout.trim(),
      err: r.stderr.trim(),
      sent: `asked: ${s.record.asked}; bytes sent after the request: ${sent.length}`,
    });
    s.server.close();
  }
}

report(rows);
