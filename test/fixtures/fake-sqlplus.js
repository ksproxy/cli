#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';

// A stand-in for sqlplus: it records each start in HOME/sql-starts.log and reads its standard input. A statement that
// holds fail ends with exit code 1 and an ORA- error that shows the CONNECT line, as a client that echoes its input
// would; any other gets one JSON line with the arguments, the input and the environment, then the mark of the run.
const input = fs.readFileSync(0, 'utf8');
const lines = input.split('\n');
const statement = lines[lines.length - 4];
const connect = lines.find((line) => line.startsWith('CONNECT '));
fs.appendFileSync(path.join(process.env.HOME, 'sql-starts.log'), `${path.basename(process.argv[1])} ${process.pid}\n`);
if (statement.includes('fail')) {
  process.stdout.write(`ERROR:\nORA-12541: no listener for ${connect}\n`);
  process.exitCode = 1;
} else {
  process.stdout.write(`${JSON.stringify({ argv: process.argv.slice(2), input, env: process.env })}\n${lines[lines.length - 3].slice('PROMPT '.length)}\n`);
}
