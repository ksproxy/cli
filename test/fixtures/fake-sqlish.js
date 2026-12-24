#!/usr/bin/env node
import fs from 'node:fs';

// A stand-in for a SQL client that takes its statement on the standard input, for the choices of sqlServiceKind
// (test/sql-service-choices.test.js). It answers with one JSON line: its arguments, environment, standard input and the
// files of its working folder with their mode. The question for the banner is answered with a banner. A host that
// starts with named fails with a text that names the service, and the input "no tls" says that
// the server has no TLS.
// An input that is a JSON object says what to print and how to end: { out, err, code, waits }.
const argv = process.argv.slice(2);
const stdin = fs.readFileSync(0, 'utf8');
const host = argv[argv.indexOf('--host') + 1] ?? '';
const files = fs.readdirSync('.').sort().map((name) => ({
  name, mode: fs.statSync(name).mode & 0o777, text: fs.readFileSync(name, 'utf8'),
}));
const failed = (text) => {
  process.stderr.write(`${text}\n`);
  process.exitCode = 1;
};

if (stdin.startsWith('{')) {
  const {
    out = '', err = '', code = 0, waits = false,
  } = JSON.parse(stdin);
  process.stdout.write(out);
  process.stderr.write(err);
  process.exitCode = code;
  if (waits) setTimeout(() => {}, 60000);
} else if (host.startsWith('named')) failed(`cannot open ${process.env.SQLISH_SERVICE}`);
else if (stdin === 'no tls') failed('server does not support SSL');
else if (stdin.includes('v$version')) process.stdout.write('BANNER\n------\nBanner of oracleish\n');
else process.stdout.write(`${JSON.stringify({ argv, env: process.env, stdin, files, cwd: process.cwd() })}\n`);
