// Point 8: names and text on a server whose default is latin1. MariaDB runs with skip-character-set-client-handshake,
// so the login does not set the session; MySQL 8.4 has no such option and takes the character set of the login.
// Point 9: no password in the arguments or the environment of the helper while a call runs (from /proc, so on Linux).
// Each script also ends with a line that says whether a password of its run is in its output.
import fs from 'node:fs';
import {
  BUILTIN_SCRIPT, helper, program, report, request, rootSql, SECRETS,
} from './lib.mjs';

const rows = [];
for (const srv of ['tr-my', 'tr-ma']) {
  const statement = "select 'é😀日本' as `näme`, char_length('é😀日本') as chars, hex(convert('é😀' using utf8mb4)) as hx, 'it''s' as `q``uote`, \"dq\" as `x`";
  const h = await helper(request(srv, { statement }));
  rows.push({ label: 'point 8: the helper', server: srv, exit: h.exitCode, out: h.stdout, err: h.stderr });
  for (const family of ['mysql', 'mariadb']) {
    const p = await program(family, srv, statement);
    rows.push({ label: `point 8: the program ${family}`, server: srv, exit: p.exitCode, out: p.stdout, err: p.stderr });
  }
  // Written by the helper, then read by the helper and by the programs.
  await helper(request(srv, { statement: 'delete from w where id = 70', readOnly: false }));
  const written = await helper(request(srv, { statement: "insert into w values (70, 'é😀日`q\"''')", readOnly: false }));
  const back = await helper(request(srv, { statement: 'select v, hex(v) from w where id = 70' }));
  rows.push({
    label: 'point 8: written by the helper, read by the helper', server: srv, exit: `${written.exitCode}/${back.exitCode}`, out: back.stdout,
    err: written.stderr + back.stderr,
  });
  for (const family of ['mysql', 'mariadb']) {
    const p = await program(family, srv, 'select v, hex(v) from w where id = 70');
    rows.push({ label: `point 8: read by the program ${family}`, server: srv, exit: p.exitCode, out: p.stdout, err: p.stderr });
  }
  // A table and a column with names outside ASCII and with backticks.
  await rootSql(srv, "create table if not exists trial.`tä``ble` (`cöl``x` varchar(10)) character set utf8mb4; delete from trial.`tä``ble`; insert into trial.`tä``ble` values ('ok')");
  const named = await helper(request(srv, { statement: 'select `cöl``x` from `tä``ble`' }));
  rows.push({ label: 'point 8: names outside ASCII, with backticks', server: srv, exit: named.exitCode, out: named.stdout, err: named.stderr });
}

// Point 9: the arguments and the environment of the helper while a call runs.
if (fs.existsSync('/proc/self/cmdline')) {
  const found = [];
  const pending = helper(request('tr-my', { user: 'sha2_user', statement: 'select sleep(2)' }));
  await new Promise((resolve) => { setTimeout(resolve, 800); });
  for (const pid of fs.readdirSync('/proc').filter((x) => /^\d+$/.test(x))) {
    try {
      const cmdline = fs.readFileSync(`/proc/${pid}/cmdline`, 'utf8');
      if (!cmdline.includes(BUILTIN_SCRIPT)) continue;
      const environ = fs.readFileSync(`/proc/${pid}/environ`, 'utf8');
      found.push({
        args: cmdline.split('\0').filter(Boolean),
        envNames: environ.split('\0').filter(Boolean).map((e) => e.split('=')[0]),
        passwordInArgs: SECRETS.some((s) => cmdline.includes(s)),
        passwordInEnv: SECRETS.some((s) => environ.includes(s)),
      });
    } catch { /* the process ended */ }
  }
  const done = await pending;
  rows.push({ label: 'point 9: the helper during a call, from /proc', server: 'tr-my', exit: done.exitCode, out: found });
} else {
  rows.push({ label: 'point 9: no /proc on this system; the arguments and the environment were not looked at' });
}

report(rows);
