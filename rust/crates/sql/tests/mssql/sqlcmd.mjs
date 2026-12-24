#!/usr/bin/env node
// A stand-in for sqlcmd that records what it gets: its arguments, its environment, its standard input and every file of
// its working folder, one JSON line in `log` beside itself. It answers --version and a run that ends with the marker.
import fs from 'node:fs';
import path from 'node:path';

const argv = process.argv.slice(2);
const files = fs.readdirSync('.').sort().map((name) => ({ name, mode: fs.statSync(name).mode & 0o777, text: fs.readFileSync(name, 'utf8') }));
const input = fs.readFileSync(0, 'utf8');
fs.appendFileSync(path.join(path.dirname(process.argv[1]), 'log'), `${JSON.stringify({ argv, env: process.env, input, files, cwd: process.cwd() })}\n`);
if (argv[0] === '--version') process.stdout.write('sqlcmd\n\nVersion: v1.11.0\n');
else {
  const marker = /^print N'(ksproxy-end-[0-9a-f-]+)'$/m.exec(files.find((file) => file.name === 'query.sql').text)[1];
  process.stdout.write(`Microsoft SQL Server 2022\n${marker}\n`);
}
