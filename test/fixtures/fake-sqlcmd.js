#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';

// A stand-in for Microsoft's Go sqlcmd. For --version it answers as version 1.11.0; started under a name that holds
// old it is version 1.9.0, and under a name that holds odbc it is the ODBC sqlcmd, which has no --version. Otherwise it
// reads the file of -i and answers with one JSON line (arguments, environment, the file and its mode, the working folder),
// then the text that the file prints at its end. The first line of the file steers it: fail prints an error on stdout
// and ends with 1, unfinished ends with 0 before the last line, slow waits, newline prints the last line between empty
// lines. A host that starts with bad-cert or refused fails as the real program does, on stdout; one that starts with
// echo repeats the user and the password in its error. One that starts with forced demands encryption, so it fails
// only with -N disable.
const argv = process.argv.slice(2);
const name = path.basename(process.argv[1]);
const after = (flag) => argv[argv.indexOf(flag) + 1];

if (argv.includes('--version')) {
  if (name.includes('odbc')) {
    process.stderr.write("Sqlcmd: '--version': Unknown Option. Enter '-?' for help.\n");
    process.exitCode = 1;
  } else {
    process.stdout.write(`sqlcmd - Install/Create/Query SQL Server, Azure SQL, and Tools\n\nVersion: v${name.includes('old') ? '1.9.0' : '1.11.0'}\n`);
  }
} else {
  const file = after('-i');
  const text = fs.readFileSync(file, 'utf8');
  const statement = text.split('\n')[0];
  const marker = /^print N'([^']*)'$/m.exec(text)?.[1] ?? '';
  const host = after('-S').slice('tcp:'.length).split(',')[0];
  const fail = (out) => {
    process.stdout.write(`${out}\n`);
    process.exitCode = 1;
  };
  if (host.startsWith('forced') && after('-N') === 'disable') fail('TLS Handshake failed: cannot read handshake packet: EOF\nTLS Handshake failed: cannot read handshake packet: EOF');
  else if (host.startsWith('reset') && after('-N') === 'disable') fail('TLS Handshake failed: cannot read handshake packet: read tcp 192.0.2.1:50000->192.0.2.2:1433: read: connection reset by peer');
  else if (host.startsWith('plain') && after('-N') === 'true') fail('server does not support encryption\nserver does not support encryption');
  else if (host.startsWith('silent')) process.exitCode = 1;
  else if (host.startsWith('twice')) fail(`${process.env.SQLCMDPASSWORD} and ${process.env.SQLCMDPASSWORD}`);
  else if (host.startsWith('refused')) fail("mssql: Login failed for user 'agent_ro'. (18456)\nmssql: Login failed for user 'agent_ro'. (18456)");
  else if (host.startsWith('echo')) fail(`\nSqlcmd: Error: ${process.env.SQLCMDUSER} \u001b[31m ${process.env.SQLCMDPASSWORD} ${'x'.repeat(400)}`);
  else if (host.startsWith('bad-cert')) fail('Sqlcmd: Error: TLS Handshake failed: tls: failed to verify certificate');
  else if (statement.includes('fail')) fail("Msg 208, Level 16, State 1, Server db1, Line 1\nInvalid object name 'fail'.");
  else if (statement.includes('unfinished')) process.stdout.write('half\n');
  else if (statement.includes('slow')) setTimeout(() => {}, 60000);
  else if (statement === 'select @@version') process.stdout.write(`Microsoft SQL Server 2022 (RTM-CU21) - 16.0.4215.2 (X64) \n${marker}\n`);
  else if (statement.includes('newline')) process.stdout.write(`row\n${marker}\n\n`);
  else {
    const seen = {
      argv, env: process.env, text, mode: fs.statSync(file).mode & 0o777, cwd: process.cwd(), home: fs.readdirSync(process.env.HOME),
    };
    process.stdout.write(`${JSON.stringify(seen)}\n${marker}\n`);
  }
}
