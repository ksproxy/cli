#!/usr/bin/env node
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';

// A stand-in for a SQL client that takes its statement on the standard input, for the choices of sqlServiceKind
// (test/sql-service-choices.test.js). It answers with one JSON line: its arguments, environment, standard input and the
// files of its working folder with their mode. The question for the banner is answered with a banner. A host that
// starts with named fails with a text that names the service, and the input "no tls" says that
// the server has no TLS.
// The input "ping N" asks --host and --port N times, one connection after the other.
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

// Sends one line on a connection to --host and --port and gives what comes back until the other end closes it.
const ask = () => new Promise((resolve) => {
  let answer = '';
  const socket = net.connect(Number(argv[argv.indexOf('--port') + 1]), host, () => socket.write('ping'));
  socket.on('data', (chunk) => { answer += chunk; });
  socket.on('error', (err) => { answer += err.code; });
  socket.on('close', () => resolve(answer));
});

if (process.env.HOME) fs.appendFileSync(path.join(process.env.HOME, 'sqlish-starts.log'), 'start\n');

if (stdin.startsWith('ping ')) {
  const answers = [];
  for (let i = 0; i < Number(stdin.slice(5)); i += 1) answers.push(await ask());
  process.stdout.write(`${JSON.stringify({ host, port: Number(argv[argv.indexOf('--port') + 1]), answers })}\n`);
} else if (stdin.startsWith('{')) {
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
